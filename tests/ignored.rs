//! Ignored files (spec §2.2 SYNC step 4, §9.3): SYNC lists them and never commits them, `ignored_quiet`
//! silences some, the watch notifies those that appeared.
//
mod common;

use
{
	common            :: { identity, Fixture                                                    } ,
	git2              :: Oid                                                                      ,
	libgitofish       :: { config::Notify, deploy, ignored, permissions::TreeOwner, sync, watch } ,
	nix::unistd       :: { getgid, getuid                                                       } ,
	pretty_assertions :: assert_eq                                                                ,
	std               :: { fs, os::unix::fs::PermissionsExt, path::PathBuf                      } ,
};


const GITIGNORE: &str = "cache/\n*.log\n.env\n";


fn first_push( f: &Fixture, files: &[(&str, &str)] ) -> Oid
{
	let c1 = f.dev_commit( &[], files );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect( "first deploy" );
	f.move_bare(c1);

	c1
}


fn seen( f: &Fixture ) -> String
{
	fs::read_to_string( ignored::seen_file(&f.target) ).unwrap_or_default()
}



/// A notify command that appends its first argument and stdin to a file.
//
fn notifier( f: &Fixture ) -> (Notify, PathBuf)
{
	let out    = f.dir.path().join( "notified.txt" );
	let script = f.dir.path().join( "notify" );


	fs::write( &script, format!("#!/bin/sh\n{{ printf 'arg %s\\n' \"$1\"; cat; }} >> {}\n", out.display()) )

		.expect( "write script" );


	fs::set_permissions( &script, fs::Permissions::from_mode(0o755) ).expect( "chmod" );

	(
		Notify
		{
			run    : vec![script.display().to_string(), "{subject}".into()] ,
			timeout: 10                                                     ,
		},
		out,
	)
}



/// SYNC lists the ignored files, inside ignored directories too, and commits none of them.
//
#[ test ]
//
fn listed_not_committed()
{
	let f = Fixture::new();

	first_push( &f, &[("index.html", "v1"), (".gitignore", GITIGNORE)] );

	f.write( ".env"     , "secret" );
	f.write( "debug.log", "log"    );
	f.write( "cache/a/b", "cached" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.committed(), None                           );
	assert_eq!( seen(&f)           , ".env\ncache/a/b\ndebug.log\n" );

	// Gone from the tree, gone from the list: one that comes back is new again.
	//
	fs::remove_file( f.path(".env") ).expect( "rm" );
	sync( &f.target, &identity() ).expect( "sync again" );

	assert_eq!( seen(&f), "cache/a/b\ndebug.log\n" );
}



/// `ignored_quiet` in `.gitofish.yml`: never listed.
//
#[ test ]
//
fn quiet_patterns()
{
	let f = Fixture::new();

	first_push
	(
		&f,
		&[
			( "index.html"   , "v1"                                           ) ,
			( ".gitignore"   , GITIGNORE                                      ) ,
			( ".gitofish.yml", "ignored_quiet: [ \"cache/**\", debug.log ]\n" ) ,
		],
	);

	f.write( "cache/a/b", "cached" );
	f.write( "debug.log", "log"    );
	f.write( "other.log", "log"    );

	sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( seen(&f), "other.log\n" );
}



/// A pattern that isn't one fails the deploy, as a bad permission rule does.
//
#[ test ]
//
fn bad_quiet_pattern_fails_the_deploy()
{
	let f  = Fixture::new();
	let c1 = f.dev_commit( &[], &[("index.html", "v1"), ( ".gitofish.yml", "ignored_quiet: [ ../x ]\n" )] );

	let error = deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect_err( "refused" );

	assert!( format!("{error:#}").contains("ignored_quiet: '../x'"), "{error:#}" );
}



/// The watch starts from what the last SYNC found: what its own first SYNC finds is news, and so is
/// what appears later, whatever SYNC found it.
//
#[ test ]
//
fn watch_notifies_what_appears()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f );
	let name          = f.target.name.clone();
	let subject       = format!( "arg gitofish: ignored files appeared in {name} on web1\n" );

	first_push( &f, &[("index.html", "v1"), (".gitignore", GITIGNORE)] );

	// Found by a fetch before the watch ran: SYNC reported it, it is not news.
	//
	f.write( ".env", "secret" );
	sync( &f.target, &identity() ).expect( "fetch" );

	// Planted before the first watch: its own SYNC finds it.
	//
	f.write( "debug.log", "log" );

	watch::watch( &f.target, &identity(), Some(&notify), "web1" ).expect( "first watch" );

	assert_eq!( fs::read_to_string(&out).expect("notified"), format!("{subject}  debug.log\n") );

	// Found by a fetch's SYNC: the watch notifies it anyway.
	//
	fs::remove_file( &out ).expect( "rm" );
	f.write( "cache/shell.php", "evil" );
	sync( &f.target, &identity() ).expect( "sync" );

	watch::watch( &f.target, &identity(), Some(&notify), "web1" ).expect( "watch" );

	assert_eq!( fs::read_to_string(&out).expect("notified"), format!("{subject}  cache/shell.php\n") );

	// Nothing new: nothing sent.
	//
	fs::remove_file( &out ).expect( "rm" );
	watch::watch( &f.target, &identity(), Some(&notify), "web1" ).expect( "watch again" );

	assert_eq!( fs::read_to_string(&out).unwrap_or_default(), "" );
}



/// Without any list (no SYNC before the watch), every ignored file the first run finds is notified.
//
#[ test ]
//
fn first_watch_without_a_list()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f );

	first_push( &f, &[("index.html", "v1"), (".gitignore", GITIGNORE)] );

	f.write( ".env", "secret" );

	watch::watch( &f.target, &identity(), Some(&notify), "web1" ).expect( "first watch" );

	assert!( fs::read_to_string(&out).expect("notified").ends_with("  .env\n") );
}



/// Not in a tree owned by root (the etc module).
//
#[ test ]
//
fn not_in_the_etc_module()
{
	let mut f = Fixture::new();

	first_push( &f, &[("index.html", "v1"), (".gitignore", GITIGNORE)] );

	f.write( "debug.log", "log" );

	// The ids of this process: nothing needs root.
	//
	let uid = getuid().as_raw();
	let gid = getgid().as_raw();

	f.target.owner = TreeOwner::Root { uid, gid };

	sync( &f.target, &identity() ).expect( "sync" );

	assert!( !ignored::seen_file(&f.target).exists() );
}
