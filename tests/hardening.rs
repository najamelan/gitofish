//! Hardening of the repos in the tree (spec §6.2, §6.1 E6): nothing in a git dir may hide a change.
//
mod common;

use
{
	common            :: { gitmodules, identity, Fixture                        } ,
	git2              :: { Oid, Repository                                      } ,
	libgitofish       :: { deploy, sync                                         } ,
	pretty_assertions :: assert_eq                                                ,
	std               :: { fs, process::Command, time::{ Duration, UNIX_EPOCH } } ,
};


/// A deployed website with `a.txt` and `b.txt`.
//
fn website() -> Fixture
{
	let f  = Fixture::new();
	let w1 = f.dev_commit( &[], &[("a.txt", "aaaa"), ("b.txt", "bbbb")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);
	f
}


/// Set index flags on `path`, as `git update-index --assume-unchanged` or `--skip-worktree` would.
//
fn mark( f: &Fixture, path: &str, flags: u16, extended: u16 )
{
	let repo      = Repository::open( &f.target.git_dir ).expect( "open" );
	let mut index = repo.index().expect( "index" );
	let mut entry = index.get_path( path.as_ref(), 0 ).expect( "entry" );

	entry.flags |= flags;
	entry.flags_extended |= extended;

	index.add( &entry ).expect( "add" );
	index.write().expect( "write" );
}


fn err( f: &Fixture ) -> String
{
	format!( "{:#}", sync( &f.target, &identity() ).expect_err("sync must refuse") )
}


/// A file marked assume-unchanged still gets its change committed.
//
#[ test ]
//
fn assume_unchanged_cleared()
{
	let f = website();

	mark( &f, "a.txt", 0x8000, 0 );
	f.write( "a.txt", "changed" );

	assert!( sync( &f.target, &identity() ).expect( "sync" ).committed().is_some() );
}


/// A file marked skip-worktree still gets its change committed.
//
#[ test ]
//
fn skip_worktree_cleared()
{
	let f = website();

	mark( &f, "b.txt", 0x4000, 0x4000 );
	f.write( "b.txt", "changed" );

	assert!( sync( &f.target, &identity() ).expect( "sync" ).committed().is_some() );
}



/// A file changed with its size kept and its mtime put back is still noticed (libgit2 compares the
/// ctime, which can't be set).
//
#[ test ]
//
fn forged_mtime_noticed()
{
	let f    = website();
	let path = f.path( "a.txt" );


	let mtime = fs::metadata( &path )

		.expect( "meta" )
		.modified()
		.expect        ( "mtime"    )
		.duration_since( UNIX_EPOCH )
		.expect( "epoch" );


	std::thread::sleep( Duration::from_millis(1100) );
	f.write( "a.txt", "AAAA" );


	let touched = Command::new( "touch" )

		.arg(  "-d"                                  )
		.arg(  format!( "@{}", mtime.as_secs_f64() ) )
		.arg( &path                                  )
		.status()
		.expect( "touch" );


	assert!( touched.success()                                                     );
	assert!( sync( &f.target, &identity() ).expect( "sync" ).committed().is_some() );
}



/// A git repo made in the tree is refused (E6): its files would be hidden in a gitlink.
//
#[ test ]
//
fn nested_repo_refused()
{
	let f = website();

	Repository::init( f.path("evil") ).expect( "init nested" );
	f.write( "evil/secret.php", "x" );

	let e = err( &f );

	assert!( e.contains("a git repo appeared in the tree at 'evil/'"), "{e}" );
}



/// Config the git dir must not have: anything gitofish doesn't write itself.
//
#[ test ]
//
fn foreign_config_refused()
{
	for (key, value) in [
		( "core.excludesFile"  , "/tmp/hide"      ) ,
		( "include.path"       , "/tmp/other"     ) ,
		( "core.fileMode"      , "false"          ) ,
		( "core.autocrlf"      , "true"           ) ,
		( "remote.gitolite.url", "/srv/other.git" ) ,
		( "filter.x.clean"     , "cat"            ) ,
	]
	{
		let f = website();


		Repository::open( &f.target.git_dir )

			.expect( "open" )
			.config()
			.expect ( "config"        )
			.set_str( key     , value )
			.expect( "set" );


		let e = err( &f );

		assert!( e.contains("which gitofish doesn't set"), "{key}: {e}" );
	}
}



/// A work tree other than the tree: refused. (One that doesn't exist, or belongs to another user,
/// libgit2 refuses already.)
//
#[ test ]
//
fn foreign_worktree_refused()
{
	let f     = website();
	let other = f.dir.path().join( "other" );

	fs::create_dir( &other ).expect( "mkdir" );


	Repository::open( &f.target.git_dir )

		.expect( "open" )
		.config()
		.expect ( "config"                                  )
		.set_str( "core.worktree", &other.to_string_lossy() )
		.expect( "set" );


	let e = err( &f );

	assert!( e.contains("which gitofish doesn't set"), "{e}" );
}



/// The same check in a submodule's git dir.
//
#[ test ]
//
fn foreign_config_in_submodule_refused()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );
	let w1  = f.dev_commit_with( &[], &[( ".gitmodules", &gitmodules( &[("css", &css.name)] ) )], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );


	Repository::open_bare( f.target.git_dir.join("modules/css") )

		.expect( "open" )
		.config()
		.expect ( "config"                      )
		.set_str( "core.excludesFile", "/tmp/x" )
		.expect( "set" );


	let e = err( &f );

	assert!( e.contains("which gitofish doesn't set"), "{e}" );
}



/// info/exclude and info/attributes: comments only.
//
#[ test ]
//
fn info_files_refused()
{
	for file in ["info/exclude", "info/attributes"]
	{
		let f = website();

		fs::write( f.target.git_dir.join(file), "# a comment\n\n*.php\n" ).expect( "write" );

		let e = err( &f );

		assert!( e.contains("has rules"), "{file}: {e}" );
	}


	let f = website();

	fs::write( f.target.git_dir.join("info/exclude"), "# only comments\n\n" ).expect( "write" );

	assert_eq!( sync( &f.target, &identity() ).expect( "comments are fine" ).committed(), None );
}



/// A deployed tree that is missing fails, with a message saying what to do (E1, Q28): SYNC and
/// DEPLOY alike, and nothing is pushed.
//
#[ test ]
//
fn missing_tree()
{
	let f = website();

	fs::remove_dir_all( &f.target.tree ).expect( "rm tree" );

	let e = err( &f );

	assert!( e.contains("is missing, but it was deployed before"), "{e}" );

	let w2 = f.dev_commit( &[f.bare_deploy().expect( "deploy" )], &[("a.txt", "2")] );
	let e  = deploy( &f.target, &identity(), f.bare_deploy().expect("deploy"), w2 ).expect_err( "deploy must refuse" );

	assert!( format!( "{e:#}" ).contains("is missing"), "{e:#}" );
}



/// An empty tree where files were (an unmounted disk) fails instead of committing the deletion of
/// everything (Q28). Deleting some files is a change like any other.
//
#[ test ]
//
fn emptied_tree()
{
	let f      = website();
	let before = f.bare_deploy();

	fs::remove_dir_all( &f.target.tree ).expect( "rm tree" );
	fs::create_dir( &f.target.tree ).expect( "empty tree" );

	let e = err( &f );

	assert!( e.contains("every file of"), "{e}" );
	assert_eq!( f.bare_deploy(), before, "nothing pushed" );

	f.write( "a.txt", "back" );

	assert!( sync( &f.target, &identity() ).expect( "one file is enough" ).committed().is_some() );
}



/// Git lock files left by a crashed run are removed (Q29), also in submodules.
//
#[ test ]
//
fn stale_git_locks_removed()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );
	let w1  = f.dev_commit_with( &[], &[( ".gitmodules", &gitmodules( &[("css", &css.name)] ) )], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);


	let locks = [
		"index.lock",
		"HEAD.lock",
		"refs/heads/deploy.lock",
		"modules/css/index.lock",
	]

	.map( |l| f.target.git_dir.join(l) );


	for lock in &locks
	{
		fs::write( lock, "" ).expect( "lock" );
	}


	f.write( "css/style.css", "changed" );

	let outcome = sync( &f.target, &identity() ).expect( "sync despite the locks" );

	assert!( outcome.committed().is_some() );

	for lock in &locks
	{
		assert!( !lock.exists(), "{}", lock.display() );
	}
}
