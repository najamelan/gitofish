//! Owners, groups and modes changed on the server in a content tree (spec §2.2 SYNC step 1): a mode is
//! recorded in `.gitofish.yml`, a group other than the runtime group fails SYNC, FIX-PERMISSIONS sets the
//! runtime group again.
//
mod common;

use
{
	common            :: { gitmodules, identity, own_group, Fixture          } ,
	git2              :: Oid                                                   ,
	libgitofish       :: { deploy, permissions, sync, sync::MESSAGE          } ,
	nix::unistd       :: { chown, getgid, getgroups, getuid, Gid             } ,
	pretty_assertions :: assert_eq                                             ,
	std               :: { fs, os::unix::fs::{ MetadataExt, PermissionsExt } } ,
};


fn first_push( f: &Fixture, files: &[(&str, &str)] ) -> Oid
{
	let c1 = f.dev_commit( &[], files );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect( "first deploy" );
	f.move_bare(c1);

	c1
}


fn chmod( f: &Fixture, path: &str, mode: u32 )
{
	fs::set_permissions( f.path(path), fs::Permissions::from_mode(mode) ).expect( "chmod" );
}


/// `.gitofish.yml` as the server commit has it.
//
fn rules_of( f: &Fixture, commit: Oid ) -> String
{
	let repo = f.target.open().expect( "open" );

	f.files_of( &repo, commit ).into_iter().find( |(p, _)| p == ".gitofish.yml" ).map( |(_, t)| t ).unwrap_or_default()
}


/// A group of this process other than its own: the runtime group of the fixture is its own.
//
fn other_group() -> Option<Gid>
{
	getgroups().ok()?.into_iter().find( |g| *g != getgid() )
}



/// A mode changed on the server is recorded as an exact rule, in the server commit: the developer sees
/// it. A second SYNC finds nothing.
//
#[ test ]
//
fn mode_recorded()
{
	let f = Fixture::new();

	first_push( &f, &[("index.html", "v1"), ("lib/a.php", "a")] );

	chmod( &f, "index.html", 0o644  );
	chmod( &f, "lib"       , 0o2755 );

	let commit = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "a server commit" );
	let repo   = f.target.open().expect( "open" );

	assert_eq!( repo.find_commit(commit).expect("commit").message().ok(), Some(MESSAGE) );

	let rules = rules_of( &f, commit );

	assert!( rules.contains("\"index.html\": 0644\n"), "{rules}" );
	assert!( rules.contains("\"lib\": 2755\n"       ), "{rules}" );

	assert_eq!( sync(&f.target, &identity()).expect("sync again").committed(), None );
}



/// The developer removes the recorded rule: the next deploy puts the default back.
//
#[ test ]
//
fn undone_by_the_developer()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );

	chmod( &f, "index.html", 0o644 );

	let synced = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "a server commit" );

	f.move_bare( synced );

	let c2 = f.dev_commit( &[synced, c1], &[("index.html", "v2")] );

	deploy( &f.target, &identity(), synced, c2 ).expect( "deploy" );

	assert_eq!( f.mode("index.html"), 0o640 );
	assert!( !f.path(".gitofish.yml").exists() );
}



/// Modes in a submodule are recorded in the superproject's `.gitofish.yml`, which also reaches into it.
//
#[ test ]
//
fn in_a_submodule()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("a.css", "1")], &[] );

	css.move_deploy(c1);

	let modules = gitmodules( &[("css", &css.name)] );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	chmod( &f, "css/a.css", 0o644 );

	let commit = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "a server commit" );

	assert!( rules_of(&f, commit).contains("\"css/a.css\": 0644\n") );
}



/// A mode no rule can express fails SYNC, naming the path.
//
#[ test ]
//
fn inexpressible_mode_fails()
{
	let f = Fixture::new();

	first_push( &f, &[("index.html", "v1")] );

	chmod( &f, "index.html", 0o666 );

	let e = format!( "{:#}", sync(&f.target, &identity()).expect_err("refused") );

	assert!( e.contains("index.html: mode 0666 was set on the server"), "{e}" );
}



/// A group other than the runtime group fails SYNC: it could give the files to another site.
//
#[ test ]
//
fn changed_group_fails()
{
	let Some( other ) = other_group()

	else
	{
		eprintln!( "skipped: this process is in no group but its own" );
		return;
	};


	let f = Fixture::new();

	first_push( &f, &[("index.html", "v1")] );

	chown( &f.path("index.html"), None, Some(other) ).expect( "chgrp" );

	let e = format!( "{:#}", sync(&f.target, &identity()).expect_err("refused") );

	assert!( e.contains("index.html"), "{e}" );
	assert!( e.contains(&format!("it must be the runtime group '{}'", own_group())), "{e}" );
}



/// FIX-PERMISSIONS sets the runtime group on every path the file owner owns, also those git doesn't track.
//
#[ test ]
//
fn deploy_sets_the_runtime_group()
{
	let Some( other ) = other_group()

	else
	{
		eprintln!( "skipped: this process is in no group but its own" );
		return;
	};


	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1"), (".gitignore", "*.log\n")] );

	f.write( "debug.log", "log" );

	chown( &f.path("debug.log"), None, Some(other) ).expect( "chgrp" );

	let c2 = f.dev_commit( &[c1], &[("index.html", "v2"), (".gitignore", "*.log\n")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );

	assert_eq!( fs::metadata(f.path("debug.log")).expect("stat").gid(), getgid().as_raw() );
}



/// A path the file owner doesn't own is listed with its owner, its mode never recorded: SYNC reports it.
/// Here the file owner is another uid, so that every path is someone else's.
//
#[ test ]
//
fn foreign_owners_listed()
{
	let f = Fixture::new();

	first_push( &f, &[("index.html", "v1"), ("lib/a.php", "a")] );

	chmod( &f, "index.html", 0o644 );

	let me    = getuid().as_raw();
	let paths = vec!["index.html".to_string(), "lib".into(), "lib/a.php".into()];
	let repo  = f.target.open().expect( "open" );

	let foreign = permissions::record_content_changes( &repo, &f.target.tree, paths, me + 1, None ).expect( "record" );

	assert_eq!
	(
		foreign,
		vec!
		[
			( "index.html".to_string(), me ) ,
			( "lib".into()            , me ) ,
			( "lib/a.php".into(), me )
		],
	);

	assert!( !f.path(".gitofish.yml").exists() );
}
