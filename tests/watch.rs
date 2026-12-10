//! The periodic check (spec §9): SYNC without an operation, skipping a held lock, and the notifications
//! of new `SECURITY` commits.
//
mod common;

use
{
	common            :: { identity, Fixture                                                     } ,
	git2              :: Oid                                                                       ,
	libgitofish       :: { config::Notify, deploy, lock::{ self, Holder }, sync, watch::{ self } } ,
	pretty_assertions :: assert_eq                                                                 ,
	std               :: { fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command     } ,
};


/// Deploy a first commit and complete the push. Returns the commit.
//
fn first_push( f: &Fixture, files: &[(&str, &str)] ) -> Oid
{
	let c1 = f.dev_commit( &[], files );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect( "first deploy" );
	f.move_bare(c1);

	c1
}



/// A notify command that appends its arguments, environment and stdin to a file. With `fail`, it then
/// fails.
//
fn notifier( f: &Fixture, fail: bool ) -> (Notify, PathBuf)
{
	let out    = f.dir.path().join( "notified.txt" );
	let script = f.dir.path().join( if fail { "notify-fail" } else { "notify" } );

	fs::write
	(
		&script,
		format!
		(
			"#!/bin/sh\n{{ printf 'arg %s\\n' \"$@\"; echo \"repo=$GITOFISH_REPO host=$GITOFISH_HOST commits=$GITOFISH_COMMITS\"; cat; }} >> {}\n{}\n",
			out.display(),
			if fail { "exit 3" } else { "exit 0" },
		),
	)
	.expect( "write script" );

	fs::set_permissions( &script, fs::Permissions::from_mode(0o755) ).expect( "chmod" );

	let notify = Notify
	{
		run    : vec![script.display().to_string(), "{subject}".into(), "{repo}@{host}".into()],
		timeout: 10,
	};

	(notify, out)
}



fn read( path: &PathBuf ) -> String
{
	fs::read_to_string( path ).unwrap_or_default()
}


fn deploy_head( f: &Fixture ) -> Oid
{
	f.tree_deploy()
}



/// The first run starts from the deployed commit: older history is not news, but a change the first
/// run finds is.
//
#[ test ]
//
fn first_run_notifies_what_it_finds()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	first_push( &f, &[("index.html", "v1")] );

	f.write( "evil.php", "evil" );

	watch::watch( &f.target, &identity(), Some( &notify ), "web1" ).expect( "watch" );

	let commit = deploy_head( &f );
	let text   = read( &out );

	assert_eq!( f.bare_deploy(), Some(commit) );
	let name = &f.target.name;

	assert!( text.contains( &format!( "arg gitofish: server changes in {name} on web1\n" ) ), "{text}" );
	assert!( text.contains( &format!( "arg {name}@web1\n"                        ) ), "{text}" );
	assert!( text.contains( &format!( "repo={name} host=web1 commits={commit}\n" ) ), "{text}" );
	assert!( text.contains( &format!( "commit {commit}\n  A evil.php\n"          ) ), "{text}" );

	assert_eq!( read( &watch::notified_file( &f.target ) ), format!( "{commit}\n" ) );

	// Nothing new: nothing sent.
	//
	fs::remove_file( &out ).expect( "rm" );
	watch::watch( &f.target, &identity(), Some( &notify ), "web1" ).expect( "watch again" );

	assert_eq!( read( &out ), "" );
}



/// A `SECURITY` commit a fetch made is notified by the next watch; a developer's deploy is not.
//
#[ test ]
//
fn commits_of_operations_notified_developers_not()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	let c1            = first_push( &f, &[("index.html", "v1")] );

	watch::watch( &f.target, &identity(), Some( &notify ), "h" ).expect( "first watch" );
	assert_eq!( read( &out ), "" );

	// A developer's push.
	//
	let c2 = f.dev_commit( &[c1], &[("index.html", "v2")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );
	f.move_bare(c2);

	// A fetch, with a change on the server.
	//
	f.write( "index.html", "hacked" );

	let security = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "a server commit" );

	watch::watch( &f.target, &identity(), Some( &notify ), "h" ).expect( "watch" );

	let text = read( &out );

	assert!( text.contains( &format!( "commits={security}\n" ) ), "{text}" );
	assert!( text.contains(  "  M index.html\n"                ), "{text}" );
	assert!( !text.contains( &c2.to_string() )                  , "{text}" );
}



/// A failed notification is tried again by the next run.
//
#[ test ]
//
fn failed_notification_retried()
{
	let f             = Fixture::new();
	let (failing, _)  = notifier( &f, true  ) ;
	let (notify, out) = notifier( &f, false ) ;
	first_push( &f, &[("index.html", "v1")] );

	watch::watch( &f.target, &identity(), Some( &notify ), "h" ).expect( "first watch" );
	let before = read( &watch::notified_file( &f.target ) );

	f.write( "index.html", "hacked" );

	let error = watch::watch( &f.target, &identity(), Some( &failing ), "h" ).expect_err( "the notification fails" );

	assert!( format!( "{error:#}" ).contains("failed"), "{error:#}" );
	assert_eq!( read( &watch::notified_file( &f.target ) ), before );

	fs::remove_file( &out ).expect( "rm" );
	watch::watch( &f.target, &identity(), Some( &notify ), "h" ).expect( "watch" );

	assert!( read( &out ).contains("  M index.html\n") );
	assert_eq!( read( &watch::notified_file( &f.target ) ), format!( "{}\n", deploy_head( &f ) ) );
}



/// Without a notify command (opt in), the watch commits and moves on: the journal has the commit.
//
#[ test ]
//
fn without_notify()
{
	let f = Fixture::new();
	first_push( &f, &[("index.html", "v1")] );

	watch::watch( &f.target, &identity(), None, "h" ).expect( "first watch" );
	f.write( "index.html", "hacked" );
	watch::watch( &f.target, &identity(), None, "h" ).expect( "watch" );

	let head = deploy_head( &f );

	assert_eq!( f.bare_deploy(), Some(head) );
	assert_eq!( read( &watch::notified_file( &f.target ) ), format!( "{head}\n" ) );
}



/// A repo an operation works on is skipped: that operation SYNCs.
//
#[ test ]
//
fn held_lock_skipped()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	let c1            = first_push( &f, &[("index.html", "v1")] );

	let mut child = Command::new( "sleep" ).arg( "60" ).spawn().expect( "spawn sleep" );
	let holder    = Holder::of_transaction( &child.id().to_string() ).expect( "holder" );

	lock::acquire( &f.target.lock, holder, |_| {} ).expect( "acquire" );

	f.write( "index.html", "hacked" );
	watch::watch( &f.target, &identity(), Some( &notify ), "h" ).expect( "watch" );

	assert_eq!( deploy_head( &f ), c1 );
	assert_eq!( read( &out )     , "" );
	lock::check( &f.target.lock, holder ).expect( "still held" );

	let _ = child.kill();
	let _ = child.wait();
}



/// A failed SYNC is notified, and is an error.
//
#[ test ]
//
fn failed_sync_notified()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	first_push( &f, &[("index.html", "v1")] );

	fs::remove_dir_all( &f.target.tree ).expect( "rm tree" );

	assert!( watch::watch( &f.target, &identity(), Some( &notify ), "h" ).is_err() );

	let text = read( &out );

	assert!( text.contains( &format!( "arg gitofish: the check of {} on h failed\n", f.target.name ) ), "{text}" );
	assert!( text.contains("missing"), "{text}" );
}



/// Long lists are cut.
//
#[ test ]
//
fn many_files_cut()
{
	let f = Fixture::new();
	first_push( &f, &[("index.html", "v1")] );


	for i in 0..60
	{
		f.write( &format!( "f{i:02}" ), "x" );
	}


	let commit = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "commit" );
	let text   = watch::describe( &f.target.open().expect( "open" ), &[commit] ).expect( "describe" );

	assert_eq!( text.lines().count(), 1 + watch::MAX_FILES + 1 );
	assert!( text.ends_with("  … and 10 more\n"), "{text}" );
}
