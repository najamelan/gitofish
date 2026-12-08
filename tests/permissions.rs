//! FIX-PERMISSIONS (spec §2.2, T10): the admin's permission script runs after every change to the
//! tree, without arguments and with a cleared environment, and its failure fails the deploy.
//
mod common;

use
{
	common            :: { identity, Fixture                               } ,
	git2              :: Oid                                                 ,
	libgitofish       :: { deploy, sync, PermissionScript                  } ,
	pretty_assertions :: assert_eq                                           ,
	std               :: { fs, os::unix::fs::PermissionsExt, path::PathBuf } ,
};



/// Install a fish permission script in the fixture, run directly instead of through sudo. It logs each
/// run to `<dir>/script.log`: the number of arguments, the working directory and whether the caller's environment (`CARGO_MANIFEST_DIR`, set by cargo) is
/// set, then runs `body`.
//
fn with_script( f: &mut Fixture, body: &str ) -> PathBuf
{
	let path = f.dir.path().join( "permissions" );
	let log  = f.dir.path().join( "script.log" );
	let tree = f.target.tree.display().to_string();

	fs::write( &path, format!
	(
		"#!/usr/bin/fish --no-config\nset tree {tree}\necho (count $argv) (pwd) (set --query CARGO_MANIFEST_DIR; and echo leaked; or echo clean) >> {}\n{body}\n",
		log.display(),
	))
	.expect( "write script" );

	fs::set_permissions( &path, fs::Permissions::from_mode(0o700) ).expect( "chmod" );

	f.target.permissions = Some( PermissionScript { path, sudo: false } );

	log
}



fn runs( log: &PathBuf ) -> Vec<String>
{
	fs::read_to_string(log).unwrap_or_default().lines().map( String::from ).collect()
}



/// It runs after the first deploy and after every deploy, with no arguments, from `/`, without the
/// caller's environment. What it changes that git doesn't track makes no server commit.
//
#[ test ]
//
fn runs_after_every_deploy()
{
	let mut f = Fixture::new();
	let log   = with_script( &mut f, "chmod 0600 $tree/secret.php" );
	let w1    = f.dev_commit( &[], &[("secret.php", "1")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	assert_eq!( runs( &log )                  , vec!["0 / clean"] );
	assert_eq!( f.mode( "secret.php" ) & 0o777, 0o600             );

	let w2 = f.dev_commit( &[w1], &[("secret.php", "2")] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "deploy" );
	f.move_bare(w2);

	assert_eq!( runs( &log ).len()            , 2     );
	assert_eq!( f.mode( "secret.php" ) & 0o777, 0o600 );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.committed(), None );
}



/// No script: nothing to do.
//
#[ test ]
//
fn absent_script()
{
	let mut f = Fixture::new();

	f.target.permissions = Some( PermissionScript
	{
		path: f.dir.path().join( "none" ) ,
		sudo: false                       ,
	});

	let w1 = f.dev_commit( &[], &[("index.html", "1")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
}



/// A failing script fails the deploy, and the tree goes back to old. The script runs again after the
/// restore, so old gets its permissions back too.
//
#[ test ]
//
fn failing_script_restores_old()
{
	let mut f = Fixture::new();
	let log   = with_script( &mut f, "test -e $tree/fail; and exit 3; true" );
	let w1    = f.dev_commit( &[], &[("index.html", "1")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	let w2 = f.dev_commit( &[w1], &[("index.html", "2"), ("fail", "")] );
	let e  = deploy( &f.target, &identity(), w1, w2 ).expect_err( "must fail" );

	assert!( format!( "{e:#}" ).contains("permission script"), "{e:#}" );
	assert!( format!( "{e:#}" ).contains("restored"), "{e:#}" );
	assert_eq!( f.read( "index.html" ).as_deref(), Some("1") );
	assert_eq!( f.read("fail"), None );
	assert_eq!( f.tree_deploy(), w1 );
	assert_eq!( runs( &log ).len(), 3, "first deploy, failed deploy, restore" );
}



/// A failing script on the first push leaves the tree as it is, and the push fails.
//
#[ test ]
//
fn failing_script_on_first_push()
{
	let mut f = Fixture::new();

	with_script( &mut f, "exit 1" );

	let w1 = f.dev_commit( &[], &[("index.html", "1")] );
	let e  = deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect_err( "must fail" );

	assert!( format!( "{e:#}" ).contains("permission script"), "{e:#}" );
}
