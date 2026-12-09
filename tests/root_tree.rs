//! FIX-PERMISSIONS in a tree that belongs to root (spec §7.4): owners in `.gitofish.yml`, root's
//! defaults, only tracked paths.
//!
//! The tests can't be root: the "root" of the tree is the current user and group, which the target's
//! `TreeOwner::Root` names as the default owner. Owners named in rules are the current user and group.
//! A deploy into a root tree sets the umask of the process to 0077: these tests have a binary of their
//! own.
//
mod common;

use
{
	common            :: { identity, Fixture                } ,
	git2              :: Oid                                  ,
	libgitofish       :: { deploy, permissions::TreeOwner   } ,
	nix::unistd       :: { getgid, getuid, Group, User      } ,
	pretty_assertions :: assert_eq                            ,
	std               :: { fs, os::unix::fs::PermissionsExt } ,
};


fn root_fixture() -> Fixture
{
	let mut f = Fixture::new();

	f.target.owner = TreeOwner::Root
	{
		uid: getuid().as_raw() ,
		gid: getgid().as_raw() ,
	};

	f
}


fn me() -> (String, String)
{
	let user  = User::from_uid( getuid() ).expect( "getpwuid" ).expect( "me" ).name;
	let group = Group::from_gid( getgid() ).expect( "getgrgid" ).expect( "my group" ).name;

	(user, group)
}


fn deploy_first( f: &Fixture, files: &[(&str, &str)] ) -> anyhow::Result<Oid>
{
	let w1 = f.dev_commit( &[], files );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 )?;
	f.move_bare(w1);
	Ok(w1)
}


fn err( r: anyhow::Result<Oid> ) -> String
{
	format!( "{:#}", r.expect_err("the deploy must fail") )
}


/// Without rules: files 0600, executables 0700, directories 0700, no setgid.
//
#[ test ]
//
fn defaults()
{
	let f = root_fixture();

	deploy_first( &f, &[("a.conf", "a"), ("run.sh", "#!/bin/sh\n"), ("sub/b.conf", "b")] ).expect( "deploy" );

	assert_eq!( f.mode( "a.conf"     ), 0o600 );
	assert_eq!( f.mode( "run.sh"     ), 0o700 );
	assert_eq!( f.mode( "sub"        ), 0o700 );
	assert_eq!( f.mode( "sub/b.conf" ), 0o600 );
}



/// Rules as in /etc: exact modes, directories get search where they have read, no forced setgid; an
/// explicit setgid stays.
//
#[ test ]
//
fn rules()
{
	let f   = root_fixture();
	let yml = "permissions:\n  \"**\": 0644\n  sudoers: 0440\n  keep: 2750\n";


	deploy_first
	(
		&f,
		&[
			( ".gitofish.yml", yml           ) ,
			( "hosts"        , "h"           ) ,
			( "sudoers"      , "s"           ) ,
			( "run.sh"       , "#!/bin/sh\n" ) ,
			( "dir/x"        , "x"           ) ,
			( "keep/y"       , "y"           ) ,
		],

	).expect( "deploy" );


	assert_eq!( f.mode( "hosts"   ), 0o644                     );
	assert_eq!( f.mode( "sudoers" ), 0o440                     );
	assert_eq!( f.mode( "run.sh"  ), 0o644 , "modes are exact" );
	assert_eq!( f.mode( "dir"     ), 0o755                     );
	assert_eq!( f.mode( "keep"    ), 0o2750                    );
	assert_eq!( f.mode( "keep/y"  ), 0o644                     );
}



/// Untracked files keep their modes: in /etc they are mtab, ld.so.cache, a package's state.
//
#[ test ]
//
fn untracked_left_alone()
{
	let f  = root_fixture();
	let w1 = deploy_first( &f, &[(".gitignore", "cache\n"), ("a.conf", "a")] ).expect( "deploy" );

	f.write( "cache", "generated" );
	fs::set_permissions( f.path("cache"), fs::Permissions::from_mode(0o644) ).expect( "chmod" );

	let w2 = f.dev_commit( &[w1], &[("a.conf", "a2")] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "second deploy" );

	assert_eq!( f.mode( "cache"  ), 0o644 );
	assert_eq!( f.mode( "a.conf" ), 0o600 );
}



/// Owners and groups by name; the owner is set through the open handle.
//
#[ test ]
//
fn owners()
{
	let f             = root_fixture();
	let (user, group) = me();
	let yml           = format!( "permissions:\n  a: 0640 {user}:{group}\n  b: 0640 :{group}\n  c: 0640 {user}\n" );

	deploy_first( &f, &[(".gitofish.yml", &yml), ("a", "a"), ("b", "b"), ("c", "c")] ).expect( "deploy" );

	for file in ["a", "b", "c"]
	{
		assert_eq!( f.mode(file), 0o640, "{file}" );
	}
}


/// A user or group the server doesn't have fails the deploy.
//
#[ test ]
//
fn unknown_owner()
{
	for who in ["nosuchuser-gitofish", ":nosuchgroup-gitofish"]
	{
		let f   = root_fixture();
		let yml = format!( "permissions:\n  a: 0640 {who}\n" );
		let e   = err( deploy_first( &f, &[(".gitofish.yml", &yml), ("a", "a")] ) );

		assert!( e.contains("on this server"), "{who}: {e}" );
	}
}


/// In a content tree, owners are an error.
//
#[ test ]
//
fn owners_refused_in_content_tree()
{
	let f = Fixture::new();
	let e = err( deploy_first( &f, &[(".gitofish.yml", "permissions:\n  a: 0640 root:shadow\n"), ("a", "a")] ) );

	assert!( e.contains("owners can only be set in a tree that belongs to root"), "{e}" );
}


/// A literal rule must name a tracked path; an untracked file doesn't count.
//
#[ test ]
//
fn literal_must_be_tracked()
{
	let f = root_fixture();
	let e = err( deploy_first( &f, &[(".gitofish.yml", "permissions:\n  missing: 0644\n"), ("a", "a")] ) );

	assert!( e.contains("'missing' in .gitofish.yml is not a tracked path"), "{e}" );
}



/// Submodules are refused in a root tree.
//
#[ test ]
//
fn no_submodules()
{
	let f   = root_fixture();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );


	let w1 =

		f.dev_commit_with( &[], &[( ".gitmodules", &common::gitmodules( &[("css", &css.name)] ) )], &[("css", c1)] );


	let e = format!( "{:#}", deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect_err("refused") );

	assert!( e.contains("a tree that belongs to root can't have them"), "{e}" );
	assert!( !f.path( "css/style.css" ).exists()                              );
}



/// A new file is never created more open than 0600 (the umask): seen in the tree as the checkout left
/// it, when the rules fail (an unknown owner) before FIX-PERMISSIONS sets any mode.
//
#[ test ]
//
fn umask()
{
	let f = root_fixture();

	let e = err( deploy_first
	(
		&f,
		&[
			( ".gitofish.yml", "permissions:\n  secret: 0644 nosuchuser-gitofish\n" ) ,
			( "secret"       , "s"                                                  ) ,
		],
	));

	assert!( e.contains("on this server"), "{e}" );
	assert_eq!( f.mode("secret"), 0o600 );
}
