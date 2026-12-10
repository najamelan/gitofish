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
use crate     :: { import::*, actions, config::Notify, lock::{ self, Holder }, sync, Identity, Target } ;
use std::time :: Duration ;


/// At most this many files of a commit are listed in a notification.
//
pub const MAX_FILES: usize = 50;


/// The periodic check of one repo (spec §9.2).
//
pub fn watch( target: &Target, identity: &Identity, notify: Option<&Notify>, host: &str ) -> Result<()>
{
	let holder = Holder::of_transaction( &std::process::id().to_string() )?;


	if !lock::try_acquire( &target.lock, holder )?
	{
		info!( "{}: watch: an operation holds the lock, skipping", target.name );

		return Ok(());
	}


	// The first run starts from what is there before it SYNCs: what it finds itself is news.
	//
	let started = start_notified( target );
	let synced  = started.and_then( |()| sync( target, identity ) );
	let release = lock::release( &target.lock, holder );


	if let Err( error ) = synced.map( |_| () ).and( release )
	{
		let subject = format!( "gitofish: the check of {} on {host} failed", target.name );


		if let Err(e) = send( target, notify, host, &subject, &format!( "{error:#}\n" ), &[] )
		{
			tracing::error!( "{}: watch: notifying the failure: {e:#}", target.name );
		}


		return Err( error );
	}


	notify_new( target, notify, host )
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

				send
				(
					target                        ,
					notify                        ,
					host                          ,
					&subject                      ,
					&describe( &repo, &commits )? ,
					&commits                      ,
				)?;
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



/// `<git_dirs>/<repo>.notified`: the last deploy commit the watch looked at.
//
pub fn notified_file( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "notified" )
}



fn notified( target: &Target ) -> Result< Option<Oid> >
{
	match fs::read_to_string( notified_file(target) )
	{
		Ok( text ) =>
		{
			Ok( Some
			(
				Oid::from_str( text.trim() )
					.with_context( || format!( "{}: not a commit id", notified_file( target ).display() ) )?
			))
		}

		Err(e) if e.kind() == io::ErrorKind::NotFound => Ok( None ),

		Err(e) => Err(e).with_context( || format!( "reading {}", notified_file( target ).display() ) )
	}
}



fn remember( target: &Target, head: Oid ) -> Result<()>
{
	fs::write( notified_file(target), format!( "{head}\n" ) )

		.with_context( || format!( "writing {}", notified_file( target ).display() ) )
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

		if repo.find_commit(oid)?.message().is_ok_and( |m| m.starts_with( sync::MESSAGE ) ) { found.push(oid); }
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
		let diff   = repo.diff_tree_to_tree( parent.as_ref(), Some( &commit.tree()? ), None )?;
		let count  = diff.deltas().len();

		text.push_str( &format!( "commit {oid}\n" ) );


		for delta in diff.deltas().take( MAX_FILES )
		{
			let status = match delta.status()
			{
				git2::Delta::Added   => 'A' ,
				git2::Delta::Deleted => 'D' ,
				_                    => 'M' ,
			};

			let path = delta.new_file().path().or_else( || delta.old_file().path() ).unwrap_or( Path::new("?") );

			text.push_str( &format!( "  {status} {}\n", path.display() ) );
		}


		if count > MAX_FILES
		{
			text.push_str( &format!( "  … and {} more\n", count - MAX_FILES ) );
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
		bail!( "notify: no program '{}' (looked for on {})", args.first().map_or( "", |s| s.as_str() ), actions::PATH );
	};


	let input = target.lock.with_extension( "notify" );

	fs::write( &input, text ).with_context( || format!( "writing {}", input.display() ) )?;

	let env = [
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
		&program                                       ,
		&args[1..]                                     ,
		Path::new("/")                                 ,
		&env                                           ,
		Some( &input )                                 ,
		Duration::from_secs( notify.timeout )          ,
		&target.lock.with_extension( "notify-output" ) ,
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
