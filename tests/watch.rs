//! The periodic check (spec §9): SYNC without an operation, skipping a held lock, and the notifications
//! of new `SECURITY` commits.
//
mod common;

use
{
	common            :: { identity, Fixture                                                              } ,
	git2              :: Oid                                                                                ,
	libgitofish       :: { config::Notify, deploy, failure, lock::{ self, Holder }, sync, watch::{ self } } ,
	pretty_assertions :: assert_eq                                                                          ,
	std               :: { fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command              } ,
};


/// How long the tests wait for a lock at most.
//
const LIMIT: std::time::Duration = std::time::Duration::from_secs(600);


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

	watch::watch( &f.target, &identity(), Some(&notify), "web1" ).expect( "watch" );

	let commit = deploy_head( &f );
	let text   = read( &out );

	assert_eq!( f.bare_deploy(), Some(commit) );
	let name = &f.target.name;

	assert!( text.contains(&format!("arg gitofish: server changes in {name} on web1\n")), "{text}" );
	assert!( text.contains(&format!("arg {name}@web1\n"                       )), "{text}" );
	assert!( text.contains(&format!("repo={name} host=web1 commits={commit}\n")), "{text}" );
	assert!( text.contains(&format!("commit {commit}\n  A evil.php\n"         )), "{text}" );

	assert_eq!( read(&watch::notified_file(&f.target)), format!("{commit}\n") );

	// Nothing new: nothing sent.
	//
	fs::remove_file( &out ).expect( "rm" );
	watch::watch( &f.target, &identity(), Some(&notify), "web1" ).expect( "watch again" );

	assert_eq!( read(&out), "" );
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

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "first watch" );
	assert_eq!( read(&out), "" );

	// A developer's push.
	//
	let c2 = f.dev_commit( &[c1], &[("index.html", "v2")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );
	f.move_bare(c2);

	// A fetch, with a change on the server.
	//
	f.write( "index.html", "hacked" );

	let security = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "a server commit" );

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch" );

	let text = read( &out );

	assert!(  text.contains(&format!("commits={security}\n")), "{text}" );
	assert!(  text.contains( "  M index.html\n"             ), "{text}" );
	assert!( !text.contains(&c2.to_string()                 ), "{text}" );
}



/// A failed notification is tried again by the next run.
//
#[ test ]
//
fn failed_notification_retried()
{
	let f              = Fixture::new()        ;
	let (failing, _  ) = notifier( &f, true  ) ;
	let (notify , out) = notifier( &f, false ) ;

	first_push( &f, &[("index.html", "v1")] );

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "first watch" );
	let before = read( &watch::notified_file(&f.target) );

	f.write( "index.html", "hacked" );

	let error = watch::watch( &f.target, &identity(), Some(&failing), "h" ).expect_err( "the notification fails" );

	assert!( format!("{error:#}").contains("failed"), "{error:#}" );
	assert_eq!( read(&watch::notified_file(&f.target)), before );

	fs::remove_file( &out ).expect( "rm" );
	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch" );

	assert!( read(&out).contains("  M index.html\n") );
	assert_eq!( read(&watch::notified_file(&f.target)), format!("{}\n", deploy_head(&f)) );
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

	assert_eq!( f.bare_deploy()                       , Some(head)          );
	assert_eq!( read(&watch::notified_file(&f.target)), format!("{head}\n") );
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

	lock::acquire( &f.target.lock, holder, LIMIT, |_| {} ).expect( "acquire" );

	f.write( "index.html", "hacked" );
	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch" );

	assert_eq!( deploy_head(&f), c1 );
	assert_eq!( read(&out)     , "" );
	lock::check( &f.target.lock, holder ).expect( "still held" );

	let _ = child.kill();
	let _ = child.wait();
}



/// A failed SYNC is notified, and is an error (spec §6.5): once, and once more when it works again.
//
#[ test ]
//
fn failed_sync_notified_once()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	let away          = f.dir.path().join( "away" );
	let name          = &f.target.name;

	first_push( &f, &[("index.html", "v1")] );

	fs::rename( &f.target.tree, &away ).expect( "move the tree away" );

	assert!( watch::watch(&f.target, &identity(), Some(&notify), "h").is_err() );
	assert!( watch::watch(&f.target, &identity(), Some(&notify), "h").is_err() );

	let text = read( &out );

	assert_eq!( text.matches(&format!("arg gitofish: {name} on h needs an admin\n")).count(), 1, "{text}" );
	assert!( text.contains("missing"), "{text}" );

	fs::rename( &away, &f.target.tree ).expect( "move it back" );

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "works again" );
	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "still works" );

	let text = read( &out );

	assert_eq!( text.matches(&format!("arg gitofish: {name} on h works again\n")).count(), 1, "{text}" );
}



/// A failure an operation wrote down is notified, even when the watch finds it fixed.
//
#[ test ]
//
fn failure_of_an_operation_notified()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );

	first_push( &f, &[("index.html", "v1")] );

	failure::record( &f.target, &anyhow::anyhow!("the disk is full") );
	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch" );

	let text = read( &out );

	assert!( text.contains(&format!("arg gitofish: {} on h failed, and works again\n", f.target.name)), "{text}" );
	assert!( text.contains("the disk is full"), "{text}" );
	assert_eq!( failure::recorded(&f.target), None, "cleared" );
}



/// An operation that holds the lock longer than operations wait for it may hang: notified, once.
//
#[ test ]
//
fn hanging_operation_notified()
{
	let mut f         = Fixture::new();
	let (notify, out) = notifier( &f, false );

	first_push( &f, &[("index.html", "v1")] );

	let mut child = Command::new( "sleep" ).arg( "60" ).spawn().expect( "spawn sleep" );
	let holder    = Holder::of_transaction( &child.id().to_string() ).expect( "holder" );

	lock::acquire( &f.target.lock, holder, LIMIT, |_| {} ).expect( "acquire" );
	std::thread::sleep( std::time::Duration::from_millis(1100) );

	f.target.lock_timeout = std::time::Duration::from_secs(1);

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch"       );
	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch again" );

	let text = read( &out );

	assert_eq!( text.matches("needs an admin").count(), 1, "{text}" );
	assert!( text.contains(&format!("(transaction {}) has held the lock", child.id())), "{text}" );

	let _ = child.kill();
	let _ = child.wait();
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
		f.write( &format!("f{i:02}"), "x" );
	}


	let commit = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "commit" );
	let text   = watch::describe( &f.target.open().expect("open"), &[commit] ).expect( "describe" );

	assert_eq!( text.lines().count(), 1 + watch::MAX_FILES + 1 );
	assert!( text.ends_with("  … and 10 more\n"), "{text}" );
}



/// A change the watch committed is notified even when its push fails (spec §6.8 W7): with the failure,
/// not only once pushing works again.
//
#[ test ]
//
fn changes_notified_when_the_push_fails()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	let name          = &f.target.name;

	first_push( &f, &[("index.html", "v1")] );


	git2::Repository::open( &f.target.git_dir )

		.expect( "git dir" )
		.remote_set_url( libgitofish::REMOTE, &libgitofish::transport::url("nosuchrepo") )
		.expect( "break the remote" );


	f.write( "evil.php", "evil" );

	assert!( watch::watch(&f.target, &identity(), Some(&notify), "h").is_err(), "the push fails" );

	let text = read( &out );

	assert!( text.contains(&format!("arg gitofish: {name} on h needs an admin\n"   )), "{text}" );
	assert!( text.contains(&format!("arg gitofish: server changes in {name} on h\n")), "{text}" );
	assert!( text.contains("  A evil.php\n"), "{text}" );
}



/// An error before SYNC (the lock file can't be opened) is notified like any other (spec §6.8 W5).
//
#[ test ]
//
fn error_before_sync_notified()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );
	let name          = &f.target.name;

	first_push( &f, &[("index.html", "v1")] );

	let _ = fs::remove_file( &f.target.lock );
	fs::create_dir( &f.target.lock ).expect( "a directory where the lock file goes" );

	assert!( watch::watch(&f.target, &identity(), Some(&notify), "h").is_err()                             );
	assert!( read(&out).contains(&format!("arg gitofish: {name} on h needs an admin\n")), "{}", read(&out) );

	fs::remove_dir( &f.target.lock ).expect( "rmdir" );

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "works again" );
	assert!( read(&out).contains(&format!("arg gitofish: {name} on h works again\n")), "{}", read(&out) );
}



/// A `.notified` that holds no commit id (a crash while it was written) starts anew, rather than failing
/// every run (spec §6.8 W9).
//
#[ test ]
//
fn cut_notified_file_starts_anew()
{
	let f             = Fixture::new();
	let (notify, out) = notifier( &f, false );

	first_push( &f, &[("index.html", "v1")] );
	fs::write( watch::notified_file(&f.target), "" ).expect( "created, never written" );

	watch::watch( &f.target, &identity(), Some(&notify), "h" ).expect( "watch" );

	assert_eq!( read(&watch::notified_file(&f.target)), format!("{}\n", deploy_head(&f)) );
	assert_eq!( read(&out), "" );
}
