//! What each subcommand does, in terms of the building blocks of spec §2.2.
//
use crate::{ import::*, adopt, deploy, lock::{ self, Holder }, sync, CliArgs, Command, ServerConfig, Target };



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

			lock::acquire( &target.lock, holder, |other|
			{
				eprintln!
				(
					"gitofish: waiting for another operation on '{}' to finish (transaction {})",
					target.name, other.pid
				)
			})?;


			// If SYNC fails, the operation stops here and POST_GIT never runs: release now. (A lock left
			// behind would only be taken over as stale once gitolite exits.)
			//
			if let Err( error ) = sync( &target, &config.identity )
			{
				lock::release( &target.lock, holder )?;
				return Err( error );
			}


			Ok(())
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
			lock::check( &target.lock, Holder::of_transaction( &transaction )? )?;

			deploy( &target, &config.identity, old, new )
		}

		Command::Adopt { repo } =>
		{
			let target = Target::from_args( &repo, config )?;

			adopt( &target, &config.identity ).map( |_| () )
		}

		Command::PostGit { repo, transaction } =>
		{
			let target = Target::from_args( &repo, config )?;
			let holder = Holder::of_transaction( &transaction )?;

			info!( "{}: post-git (transaction {transaction})", target.name );

			// SYNC also pushes what DEPLOY committed: the hook can't, as the transaction locks the ref.
			// Release the lock whatever SYNC does: the operation is over.
			//
			let synced   = sync( &target, &config.identity );
			let released = lock::release( &target.lock, holder );

			synced.map( |_| () ).and( released )
		}
	}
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
