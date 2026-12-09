//! Hardening of the repos in the tree (spec §6.2): settings in a git dir that could hide changes or
//! change what gitofish does are refused, not trusted.
//!
//! The git dirs belong to the file owner, and nothing else can write to them. Still, gitofish only
//! accepts what it wrote itself, so that a git dir changed by hand (or by an attacker who got that
//! far) makes it fail (P6) instead of quietly hiding changes.
//!
//! What libgit2 does and doesn't do, measured (spec §6.2):
//! - it reads no system or global config (`isolate_from_git_config`), runs no hooks, and has no
//!   fsmonitor or untracked cache;
//! - it notices a changed file whose mtime was put back: it also compares the ctime, which can't be
//!   set;
//! - it honours the git dir's config (`core.excludesFile`, `include.path`, …), `info/exclude`,
//!   `info/attributes`, and the assume-unchanged and skip-worktree bits of the index. These are
//!   checked here, or cleared ([`clear_index_bits`]).
//
use crate              :: { import::*, transport } ;
use std::os::unix::ffi :: OsStrExt                 ;



/// Check the git dir of a repo of the tree: its config holds only what gitofish writes, and its
/// `info/exclude` and `info/attributes`, when present, only comments. `worktree`: the work tree the
/// config must name, when known (the superproject; submodules get theirs set when opened).
//
pub fn check( repo: &Repository, label: &str, worktree: Option<&Path> ) -> Result<()>
{
	let config      = repo.config()?.open_level( ConfigLevel::Local )?;
	let mut entries = config.entries( None )?;


	while let Some( entry ) = entries.next()
	{
		let entry = entry?;
		let name  = entry.name().unwrap_or_default().to_string();
		let value = entry.value().unwrap_or_default().to_string();

		if !allowed( &name, &value, worktree )
		{
			bail!
			(
				"{label}: the git dir's config has '{name} = {value}', which gitofish doesn't set: refusing to work with it (spec §6.2)"
			);
		}
	}


	for file in ["info/exclude", "info/attributes"]
	{
		let path = repo.path().join( file );

		let text = match fs::read_to_string( &path )
		{
			Ok( text ) => text                                                         ,
			Err(e) if e.kind() == io::ErrorKind::NotFound => continue                  ,
			Err(e) => return Err(e).context( format!( "reading {}", path.display() ) ) ,
		};

		if text.lines().any( |l| !l.trim().is_empty() && !l.trim_start().starts_with('#') )
		{
			bail!
			(
				"{label}: {} has rules: they would hide files or change how they are read (spec §6.2)",
				path.display()
			);
		}
	}


	Ok(())
}



/// A config entry gitofish writes itself (CREATE, submodules), with the value it writes.
//
fn allowed( name: &str, value: &str, worktree: Option<&Path> ) -> bool
{
	let gitofish_url =

		|v: &str| v.strip_prefix( &transport::url("") ).is_some_and( |r| transport::check_repo_name(r).is_ok() );


	match name.split('.').collect::<Vec<_>>().as_slice()
	{
		[ "core"     , "bare"                              ] => value == "false"                                                         ,
		[ "core"     , "repositoryformatversion"           ] => value == "0"                                                             ,
		[ "core"     , "filemode"                          ] => value == "true"                                                          ,
		[ "core"     , "logallrefupdates"                  ] => value == "true"                                                          ,
		[ "core"     , "worktree"                          ] => worktree.is_none_or( |w| Path::new( value.trim_end_matches('/') ) == w ) ,
		[ "remote"   , "gitolite"               , "url"    ] => gitofish_url( value )                                                    ,
		[ "remote"   , "gitolite"               , "fetch"  ] => value == "+refs/heads/*:refs/remotes/gitolite/*"                         ,
		[ "branch"   , branch                   , "remote" ] => value == "gitolite" && !branch.is_empty()                                ,
		[ "branch"   , branch                   , "merge"  ] => value == format!( "refs/heads/{branch}" )                                ,
		[ "submodule", _                        , "url"    ] => gitofish_url( value )                                                    ,
		_ => false
	}
}



/// Clear the assume-unchanged and skip-worktree bits of every index entry: a file marked that way
/// could change without git noticing. gitofish never sets them.
//
pub fn clear_index_bits( index: &mut Index ) -> Result<()>
{
	const ASSUME_UNCHANGED: u16 = 0x8000;
	const SKIP_WORKTREE   : u16 = 0x4000;


	let marked: Vec<IndexEntry> = index

		.iter()
		.filter( |e|
		{
			   e.flags & ASSUME_UNCHANGED       != 0
			|| e.flags_extended & SKIP_WORKTREE != 0
		})
		.collect();


	for mut entry in marked
	{
		warn!( "clearing assume-unchanged/skip-worktree of {}", String::from_utf8_lossy( &entry.path ) );

		entry.flags &= !ASSUME_UNCHANGED;
		entry.flags_extended &= !SKIP_WORKTREE;

		index.add( &entry )?;
	}


	Ok(())
}



/// Every tracked file of the repo is gone from its work tree, at once: an unmounted disk, a restore
/// that didn't run, not a change to record (spec E1, Q28). Fail instead of committing the deletion of
/// everything.
//
pub fn check_not_emptied( repo: &Repository, index: &Index, label: &str ) -> Result<()>
{
	let Some( work_dir ) = repo.workdir()

	else
	{
		return Ok(());
	};


	let mut files = index.iter().filter( |e| e.mode != 0o160000 ).peekable();


	if files.peek().is_none()
	{
		return Ok(());
	}


	let any_left = files.any( |e|
	{
		let path = std::ffi::OsStr::from_bytes( &e.path );
		fs::symlink_metadata( work_dir.join(path) ).is_ok()
	});


	if !any_left
	{
		bail!
		(
			"{label}: every file of {} is gone: an unmounted disk? Refusing to record it as deleted (spec Q28)",
			work_dir.display()
		);
	}


	Ok(())
}



/// Delete the lock files git leaves in a git dir (`index.lock`, `HEAD.lock`, `refs/…/x.lock`, …),
/// submodules included (spec E5, Q29).
///
/// Call only while holding the repo's own lock (`lock.rs`): only gitofish writes in the git dirs, and
/// only under that lock, so any git lock file found then was left by a run that crashed. libgit2 would
/// refuse to work until an admin removed it.
//
pub fn remove_stale_git_locks( git_dir: &Path ) -> Result<()>
{
	if !git_dir.is_dir()
	{
		return Ok(());
	}


	for entry in fs::read_dir( git_dir ).with_context( || format!( "reading {}", git_dir.display() ) )?
	{
		let entry = entry?;
		let path  = entry.path();
		let kind  = entry.file_type()?;

		// objects/ holds no git locks, and can be large.
		//
		if kind.is_dir() && entry.file_name() != "objects"
		{
			remove_stale_git_locks( &path )?;
		}

		else if    kind.is_file()
		          && path.extension().is_some_and( |e| e == "lock" )
		{
			warn!( "removing the stale git lock {}", path.display() );
			fs::remove_file( &path ).with_context( || format!( "removing {}", path.display() ) )?;
		}
	}


	Ok(())
}
