//! What each subcommand does, in terms of the building blocks of spec §2.2.
//
use
{
	crate :: { import::*, adopt, apt, cli::AptStep, config, deploy, failure, lock::{ self, Holder } } ,
	crate :: { record, sync, sync_locked, watch, CliArgs, Command, ServerConfig, Target             } ,
};



/// Run a subcommand.
//
pub fn run( args: CliArgs, config: &ServerConfig ) -> Result<()>
{
	match args.command
	{
		Command::PreGit { repo, transaction, user, access, verb } =>
		{
			let target = Target::from_args( &repo, config )?;
			let holder = Holder::of_transaction( &transaction )?;

			info!( "{}: pre-git, {user} {access} {verb} (transaction {transaction})", target.name );

			// LOCK and RECOVER, then SYNC. If anything fails, the operation stops here and POST_GIT never
			// runs: release now. (A lock left behind would only be taken over as stale once gitolite exits.)
			//
			let synced = record::lock_and_recover( &target, holder ).and_then( |()|
			{
				sync( &target, &config.identity ).map( |_| () ).or_else( |error|
				{
					lock::release( &target.lock, holder )?;
					Err( error )
				})
			});

			reported( &target, synced )
		}

		Command::Deploy { repo, transaction, user } =>
		{
			let target = Target::from_args( &repo, config )?;


			let Some( (old, new) ) = deploy_branch_update( &target, io::stdin().lock() )?

			else
			{
				return Ok(());
			};


			info!( "{}: deploy for {user} (transaction {transaction})", target.name );

			// PRE_GIT's SYNC ran under this lock: that is what makes the deploy a fast-forward of the tree.
			//
			lock::check( &target.lock, Holder::of_transaction(&transaction)? )?;

			let deployed = deploy( &target, &config.identity, old, new );


			// A deploy that failed is the developer's to fix (a refusal, spec §6 F6), unless its restore
			// failed too: then the record says so, and the tree needs an admin.
			//
			if    deployed.is_err()
			   && matches!( record::read(&target), Ok( Some(r) ) if r.state == record::State::RestoreFailed )
			{
				return reported( &target, deployed );
			}


			deployed
		}

		Command::Committed { repo, transaction } =>
		{
			let target = Target::from_args( &repo, config )?;


			let Some( (_, new) ) = deploy_branch_update( &target, io::stdin().lock() )?

			else
			{
				return Ok(());
			};


			info!( "{}: committed {new} (transaction {transaction})", target.name );

			deploy::committed( &target, new )
		}

		Command::Adopt { repo } =>
		{
			let target = Target::from_args( &repo, config )?;

			adopt( &target, &config.identity ).map( |_| () )
		}

		Command::Recover { repo } =>
		{
			let target = Target::from_args( &repo, config )?;
			let before = record::read( &target )?;

			record::recover_locked( &target )?;


			match before
			{
				None           => say!( "gitofish: '{}' has no deploy that didn't end"                   , target.name                         ) ,
				Some( record ) => say!( "gitofish: '{}': the deploy of {} (was {}) is finished or undone", target.name, record.new, record.old ) ,
			}


			Ok(())
		}

		Command::Apt { step, repo } =>
		{
			// The installer upgrades the server (spec §3.6): the binary may be replaced under this run, and
			// the lock is the installer's to wait for. The next operation records the changes.
			//
			if Path::new( config::MAINTENANCE ).exists()
			{
				say!( "gitofish: the server is being upgraded, apt {step:?} records nothing" );

				return Ok(());
			}


			let target = Target::from_args( &repo, config );


			let result = target.as_ref().map_err( |e| anyhow!( "{e:#}" ) ).and_then( |target|
			{
				let done = match step
				{
					AptStep::Pre  => apt::pre( target, &config.identity )  ,
					AptStep::Post => apt::post( target, &config.identity ) ,
				};

				reported( target, done )
			});


			// A hook never stops apt: a failed hook must not block security updates (spec §7.8).
			//
			if let Err( error ) = result
			{
				tracing::error!( "apt {step:?}: {error:#}" );

				say!
				(
					"gitofish: the apt hook failed: {error:#}
					 gitofish: apt goes on; the next fetch or push records the changes as a SECURITY commit"
				);
			}


			Ok(())
		}

		Command::Commit { message, repo } =>
		{
			let target = Target::from_args( &repo, config )?;
			let done   = sync_locked( &target, &config.identity, &message ).map( |_| () );

			reported( &target, done )
		}

		Command::Watch { repo } =>
		{
			// The installer upgrades the server (spec §3.6): the next run checks.
			//
			if Path::new( config::MAINTENANCE ).exists()
			{
				return Ok(());
			}


			let target = Target::from_args( &repo, config )?;

			watch::watch
			(
				&target                ,
				&config.identity       ,
				config.notify.as_ref() ,
				&watch::host_name()    ,
			)
		}

		Command::PostGit { repo, transaction } =>
		{
			let target = Target::from_args( &repo, config )?;
			let holder = Holder::of_transaction( &transaction )?;

			info!( "{}: post-git (transaction {transaction})", target.name );

			// RECOVER first: a ref update that failed after the deploy hook said yes leaves the tree at the
			// pushed commit, and git doesn't tell the hook (spec §6.1 E33, §91.4). Then SYNC, which also
			// pushes what DEPLOY committed: the hook can't, as the transaction locks the ref. Release the
			// lock whatever happens: the operation is over.
			//
			let synced   = record::recover( &target ).and_then( |()| sync( &target, &config.identity ).map( |_| () ) );
			let released = lock::release( &target.lock, holder );

			reported( &target, synced ).and( released )
		}
	}
}



/// Failures of SYNC and RECOVER need an admin (spec §6 F6): write them down for the periodic check to
/// notify (§6.5). Success clears what an earlier operation wrote down.
//
fn reported( target: &Target, result: Result<()> ) -> Result<()>
{
	match &result
	{
		Ok(())   => failure::clear( target )       ,
		Err(err) => failure::record( target, err ) ,
	}


	result
}



/// Find the update of the deploy branch in the `reference-transaction` hook's input:
/// `<old> <new> <ref>` per line. Other refs are not gitofish's concern (P1).
///
/// Deleting the deploy branch never reaches this point (gitolite's rules deny it, spec §3.4). If it
/// does, refuse it: there would be nothing left to deploy.
//
pub fn deploy_branch_update( target: &Target, input: impl io::BufRead ) -> Result< Option<(Oid, Oid)> >
{
	let wanted    = target.branch_ref();
	let mut found = None;


	for line in input.lines()
	{
		let line   = line?;
		let fields = line.split(' ').collect::<Vec<_>>();


		let [old, new, name] = fields[..]

		else
		{
			bail!( "unexpected reference-transaction input: '{line}'" );
		};


		if name != wanted { continue }

		let (old, new) = ( Oid::from_str(old)?, Oid::from_str(new)? );

		if new.is_zero() { bail!( "refusing to delete the deploy branch of '{}'", target.name ); }

		if found.replace( (old, new) ).is_some()
		{
			bail!( "the deploy branch of '{}' appears twice in one transaction", target.name );
		}
	}


	Ok( found )
}
