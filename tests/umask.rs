//! The umask of a deploy into a tree that belongs to root (spec §7.4): a new file is never created more
//! open than 0600.
//!
//! A binary of its own: the umask belongs to the process, and gitofish changes it for a moment around
//! each program it starts (`actions::run_command`). In a binary of tests that run in parallel, another
//! test's validator could start just while this one checks out.
//
mod common;

use
{
	common            :: { identity, Fixture              } ,
	git2              :: Oid                                ,
	libgitofish       :: { deploy, permissions::TreeOwner } ,
	nix::unistd       :: { getgid, getuid                 } ,
	pretty_assertions :: assert_eq                          ,
};



/// Seen in the tree as the checkout left it, when FIX-PERMISSIONS fails (a chown these tests can't do)
/// before it sets any mode.
//
#[ test ]
//
fn umask()
{
	let mut f = Fixture::new();

	f.target.owner = TreeOwner::Root
	{
		uid: getuid().as_raw() ,
		gid: getgid().as_raw() ,
	};

	let w1 = f.dev_commit
	(
		&[],
		&[
			( ".gitofish.yml", "permissions:\n  secret: 0644 root\n" ) ,
			( "secret"       , "s"                                   ) ,
		],
	);

	let e = format!( "{:#}", deploy(&f.target, &identity(), Oid::ZERO_SHA1, w1).expect_err("the deploy must fail") );

	assert!( e.contains("not permitted"), "these tests aren't root: the chown fails after the checkout: {e}" );
	assert_eq!( f.mode("secret"), 0o600 );
}
