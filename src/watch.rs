//! The periodic check (spec §9): SYNC without a git operation, and tell someone about server changes.
//!
//! A systemd timer runs `gitofish watch` for each managed repo. It SYNCs under the repo lock, skipping a
//! repo an operation works on, then notifies the `SECURITY` commits that are new since the last run,
//! whatever made them: this one, or a fetch or push. Only the watch notifies: an operation never waits on
//! a notification.
//!
//! The notification is a command the admin configures (`notify` in the server configuration). Without
//! one, each new commit is a warning in the journal.
//
use
{
	crate :: { import::*, actions, config::Notify, failure, ignored   } ,
	crate :: { lock::{ self, Holder }, record, sync, Identity, Target } ,
};



use std::time::Duration;


/// At most this many files of a commit are listed in a notification.
//
pub const MAX_FILES: usize = 50;


/// The periodic check of one repo (spec §9.2), and what needs an admin (§6.5).
///
/// Every error of the check is written down and notified once, wherever it happens (spec §6.8 W5), and
/// the new `SECURITY` commits are notified whatever SYNC did: a change committed by a SYNC whose push
/// failed is news too (W7).
//
pub fn watch( target: &Target, identity: &Identity, notify: Option<&Notify>, host: &str ) -> Result<()>
{
	// What an operation wrote down before this run: notified even if this run finds it fixed.
	//
	let earlier = failure::recorded( target );
	let checked = check( target, identity, notify, host );


	// An operation holds the lock: it SYNCs anyway.
	//
	if matches!( checked, Ok(false) )
	{
		return Ok(());
	}


	let current = match &checked
	{
		Ok(_) =>
		{
			failure::clear( target );
			None
		}

		Err( error ) =>
		{
			failure::record( target, error );
			Some( format!("{error:#}") )
		}
	};


	let told = tell( target, notify, host, current.as_deref(), earlier.as_deref() )

		.and_then( |()| tell_unrun( target, notify, host ) );


	if let Err(e) = &told { tracing::error!( "{}: watch: notifying: {e:#}", target.name ); }

	let new     = notify_new( target, notify, host );
	let ignored = notify_ignored( target, notify, host );

	checked.map( |_| () ).and(new).and( ignored ).and( told )
}



/// Take the lock without waiting, RECOVER, SYNC, release. `false` when an operation holds the lock: then
/// it is skipped, and if the operation holds it longer than operations wait for it, it hangs (spec §6.5).
//
fn check( target: &Target, identity: &Identity, notify: Option<&Notify>, host: &str ) -> Result<bool>
{
	let holder = Holder::of_transaction( &std::process::id().to_string() )?;


	if !lock::try_acquire( &target.lock, holder )?
	{
		match lock::held_longer( &target.lock, target.lock_timeout )?
		{
			Some( (other, _) ) =>
			{
				let failure = format!
				(
					"an operation (transaction {}) has held the lock of '{}' for more than {}: it may hang",
					other.pid                          ,
					target.name                        ,
					lock::minutes(target.lock_timeout) ,
				);

				tell( target, notify, host, Some(&failure), None )?;
			}

			None => info!( "{}: watch: an operation holds the lock, skipping", target.name )
		}


		return Ok( false );
	}


	// RECOVER first, like every operation. The first run starts from what is there before it SYNCs: what
	// it finds itself is news.
	//
	let synced = record::recover( target )

		.and_then( |()| start_notified( target ) )
		.and_then( |()| start_ignored_notified( target ) )
		.and_then( |()| sync( target, identity ).map( |_| () ) );


	synced.and( lock::release(&target.lock, holder) )?;

	Ok( true )
}



/// Notify a failure that needs an admin once, and once more when it is gone (spec §6.5). `current` is the
/// failure now; `passing` one that an operation wrote down before this run, which may be gone now.
//
fn tell( target: &Target, notify: Option<&Notify>, host: &str, current: Option<&str>, passing: Option<&str> )

	-> Result<()>
{
	let last = failure::notified( target );
	let name = &target.name;

	match current
	{
		Some( failure ) if last.as_deref() != Some( failure ) =>
		{
			warn!( "{name}: needs an admin: {failure}" );

			send
			(
				target                                                  ,
				notify                                                  ,
				host                                                    ,
				&format!( "gitofish: {name} on {host} needs an admin" ) ,
				&format!( "{failure}\n"                               ) ,
				&[]                                                     ,
			)?;

			failure::set_notified( target, Some(failure) )
		}

		Some(_) => Ok(()),

		None => match passing
		{
			Some( failure ) if last.as_deref() != Some( failure ) =>
			{
				send
				(
					target                                                           ,
					notify                                                           ,
					host                                                             ,
					&format!( "gitofish: {name} on {host} failed, and works again" ) ,
					&format!( "{failure}\n"                                        ) ,
					&[]                                                              ,
				)?;

				failure::set_notified( target, None )
			}

			_ if last.is_some() =>
			{
				info!( "{name}: works again" );

				send
				(
					target                                             ,
					notify                                             ,
					host                                               ,
					&format!("gitofish: {name} on {host} works again") ,
					""                                                 ,
					&[]                                                ,
				)?;

				failure::set_notified( target, None )
			}

			_ => Ok(())
		}
	}
}



/// Notify the actions of deploys that landed but never ran them (spec §6.1 E37).
//
fn tell_unrun( target: &Target, notify: Option<&Notify>, host: &str ) -> Result<()>
{
	let Some( text ) = failure::unrun_pending( target )

	else
	{
		return Ok(());
	};


	send
	(
		target                                                               ,
		notify                                                               ,
		host                                                                 ,
		&format!("gitofish: actions of {} on {host} never ran", target.name) ,
		&text ,
		&[]   ,
	)?;

	failure::unrun_notified( target )
}



/// Notify the `SECURITY` commits on the deploy branch that are new since the last run (spec §9.3), and
/// remember how far it got. When the notification fails, the next run tries again.
//
pub fn notify_new( target: &Target, notify: Option<&Notify>, host: &str ) -> Result<()>
{
	let Some( head ) = deploy_head( target )?

	else
	{
		return Ok(());
	};


	let Some( seen ) = notified( target )?

	else
	{
		return remember( target, head );
	};


	if seen == head
	{
		return Ok(());
	}


	let repo    = target.open()?;
	let commits = security_commits( &repo, seen, head )?;


	if !commits.is_empty()
	{
		match notify
		{
			Some(_) =>
			{
				let subject = format!( "gitofish: server changes in {} on {host}", target.name );

				let sent = send
				(
					target                      ,
					notify                      ,
					host                        ,
					&subject                    ,
					&describe(&repo, &commits)? ,
					&commits                    ,
				);

				// Tried again at the next run; meanwhile the journal has them, as without a command (spec §6.8
				// W8).
				//
				if let Err( error ) = sent
				{
					for commit in &commits
					{
						warn!( "{}: server changes recorded in {commit} (not notified yet)", target.name );
					}


					return Err( error );
				}
			}

			None =>
			{
				for commit in &commits
				{
					warn!( "{}: server changes recorded in {commit}", target.name );
				}
			}
		}
	}


	remember( target, head )
}



/// Without an `.ignored-notified` file, start from what the last SYNC found, before this run's SYNC (spec
/// §9.3): what this run finds is news. Without any list, from none.
//
fn start_ignored_notified( target: &Target ) -> Result<()>
{
	let file = ignored::notified_file( target );


	if ignored::read_list( &file )?.is_some()
	{
		return Ok(());
	}


	let seen = ignored::read_list( &ignored::seen_file(target) )?.unwrap_or_default();

	ignored::write_list( &file, &seen )
}



/// Notify the ignored files that appeared since the last notification, whatever SYNC found them (spec
/// §9.3). A run that never got to [`start_ignored_notified`] starts from the list as it is.
//
fn notify_ignored( target: &Target, notify: Option<&Notify>, host: &str ) -> Result<()>
{
	let Some(now) = ignored::read_list( &ignored::seen_file(target) )?

	else
	{
		return Ok(());
	};


	let file = ignored::notified_file( target );


	if let Some( before ) = ignored::read_list( &file )?
	{
		let new: Vec<String> = now.iter().filter( |p| !before.contains(p) ).cloned().collect();

		// Without a command, SYNC's warning in the journal is all there is.
		//
		if !new.is_empty() && notify.is_some()
		{
			send
			(
				target ,
				notify ,
				host   ,
				&format!("gitofish: ignored files appeared in {} on {host}", target.name),
				&ignored::listing(&new) ,
				&[]                     ,
			)?;
		}
	}


	ignored::write_list( &file, &now )
}



/// `<git_dirs>/<repo>.notified`: the last deploy commit the watch looked at.
//
pub fn notified_file( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "notified" )
}



fn notified( target: &Target ) -> Result< Option<Oid> >
{
	let file = notified_file( target );

	match fs::read_to_string( &file )
	{
		Ok( text ) => match Oid::from_str( text.trim() )
		{
			Ok(oid) => Ok(Some(oid)),

			// A crash while it was written, before it was written atomically: start anew, as for a commit gone
			// from the history (spec §6.8 W9).
			//
			Err(_) =>
			{
				warn!( "watch: {} holds no commit id, starting from the deploy commit", file.display() );
				Ok( None )
			}
		}

		Err(e) if e.kind() == io::ErrorKind::NotFound => Ok( None ),

		Err(e) => Err(e).with_context( || format!( "reading {}", file.display() ) )
	}
}



fn remember( target: &Target, head: Oid ) -> Result<()>
{
	record::write_atomic( &notified_file(target), &format!("{head}\n") )

		.with_context( || format!( "writing {}", notified_file(target).display() ) )
}


/// Without a `.notified` file, start from the deploy commit as it is.
//
fn start_notified( target: &Target ) -> Result<()>
{
	if notified( target )?.is_some()
	{
		return Ok(());
	}


	match deploy_head( target )?
	{
		Some( head ) => remember( target, head ) ,
		None         => Ok(())                   ,
	}
}



/// The deploy branch of the tree, `None` before the first deploy.
//
fn deploy_head( target: &Target ) -> Result< Option<Oid> >
{
	if !target.git_dir.exists()
	{
		return Ok( None );
	}


	let repo = target.open()?;

	match repo.find_reference( &target.branch_ref() )
	{
		Ok(r) => Ok( r.target() )                                     ,
		Err(e) if e.code() == git2::ErrorCode::NotFound => Ok( None ) ,
		Err(e) => Err( e.into() )                                     ,
	}
}



/// The `SECURITY` commits after `seen` up to `head`, oldest first. If `seen` isn't in the history any
/// more, nothing: there is no telling what is new.
//
fn security_commits( repo: &Repository, seen: Oid, head: Oid ) -> Result< Vec<Oid> >
{
	if repo.find_commit( seen ).is_err()
	{
		warn!( "watch: the last commit looked at, {seen}, is gone: starting from {head}" );

		return Ok( Vec::new() );
	}


	let mut walk = repo.revwalk()?;

	walk.set_sorting( git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE )?;
	walk.push( head )?;
	walk.hide( seen )?;

	let mut found = Vec::new();


	for oid in walk
	{
		let oid = oid?;

		if repo.find_commit(oid)?.message().is_ok_and( |m| m.starts_with( sync::MESSAGE ) )
		{
			found.push(oid);
		}
	}


	Ok( found )
}



/// The text of a notification: per commit, its id and the files it changed.
//
pub fn describe( repo: &Repository, commits: &[Oid] ) -> Result<String>
{
	let mut text = String::new();


	for oid in commits
	{
		let commit = repo.find_commit( *oid )?;
		let parent = commit.parents().next().map( |p| p.tree() ).transpose()?;
		let diff   = repo.diff_tree_to_tree( parent.as_ref(), Some(&commit.tree()?), None )?;
		let count  = diff.deltas().len();

		text.push_str( &format!("commit {oid}\n") );


		for delta in diff.deltas().take( MAX_FILES )
		{
			let status = match delta.status()
			{
				git2::Delta::Added   => 'A' ,
				git2::Delta::Deleted => 'D' ,
				_                    => 'M' ,
			};

			let path = delta.new_file().path().or_else( || delta.old_file().path() ).unwrap_or( Path::new("?") );

			text.push_str( &format!("  {status} {}\n", path.display()) );
		}


		if count > MAX_FILES
		{
			text.push_str( &format!("  … and {} more\n", count - MAX_FILES) );
		}
	}


	Ok( text )
}



/// Run the notify command (spec §9.3), with `text` on stdin. Nothing without one.
//
fn send( target: &Target, notify: Option<&Notify>, host: &str, subject: &str, text: &str, commits: &[Oid] )

	-> Result<()>
{
	let Some( notify ) = notify

	else
	{
		return Ok(());
	};


	let args: Vec<String> = notify

		.run
		.iter()
		.map( |a| a.replace( "{subject}", subject ).replace( "{repo}", &target.name ).replace( "{host}", host ) )
		.collect();


	let Some( program ) = args.first().and_then( |p| actions::program(p) )

	else
	{
		bail!( "notify: no program '{}' (looked for on {})", args.first().map_or("", |s| s.as_str()), actions::PATH );
	};


	let input = target.lock.with_extension( "notify" );

	fs::write( &input, text ).with_context( || format!( "writing {}", input.display() ) )?;

	let env =
	[
		( "GITOFISH_REPO", target.name.clone() ) ,
		( "GITOFISH_HOST", host.to_string()    ) ,
		(
			"GITOFISH_COMMITS",
			commits
				.iter()
				.map( Oid::to_string )
				.collect::<Vec<_>>()
				.join(" "),
		),
	];

	let result = actions::run_command
	(
		&program                                     ,
		&args[1..]                                   ,
		Path::new("/")                               ,
		&env                                         ,
		Some(&input)                                 ,
		Duration::from_secs(notify.timeout)          ,
		&target.lock.with_extension("notify-output") ,
	);

	let _ = fs::remove_file( &input );

	let (ok, output) = result?;


	if !ok
	{
		bail!( "notify: {} failed: {}", program.display(), output.trim() )
	}


	info!( "{}: notified: {subject}", target.name );

	Ok(())
}



/// The host name, for `{host}`.
//
pub fn host_name() -> String
{
	fs::read_to_string( "/proc/sys/kernel/hostname" )

		.map( |h| h.trim().to_string() )
		.unwrap_or_else( |_| "unknown".into() )
}
