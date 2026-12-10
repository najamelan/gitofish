//! The deploy record and RECOVER (spec §6.3): a deploy finishes or is undone, also when the process
//! died or git failed to move the ref after the deploy said yes (§6.1 E29, E30, E33).
//
mod common;

use
{
	common            :: { identity, Fixture                                       } ,
	git2              :: Oid                                                         ,
	libgitofish       :: { deploy, record::{ self, Record, State }, sync, Relation } ,
	pretty_assertions :: assert_eq                                                   ,
	std               :: { fs, os::unix::fs::PermissionsExt                        } ,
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



/// A deploy writes its record, and the `committed` state removes it.
//
#[ test ]
//
fn record_from_deploy_to_committed()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );

	assert_eq!
	(
		record::read(&f.target).expect("read"),
		Some(Record
		{
			old  : c1,
			new  : c2,
			state: State::Deployed
		}),
	);

	f.move_bare(c2);

	assert_eq!( record::read(&f.target).expect("read"), None );
}



/// git fails to move the ref after the deploy said yes (E33): RECOVER, in POST_GIT or the next
/// operation, restores old. Without it, SYNC would push the commit whose push failed.
//
#[ test ]
//
fn ref_update_failed_restores_old()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2"), ("b.txt", "new")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );

	assert!( sync(&f.target, &identity()).is_err(), "SYNC refuses while there is a record" );

	record::recover( &f.target ).expect( "recover" );

	assert_eq!( f.tree_deploy()                       , c1        );
	assert_eq!( f.read("a.txt").as_deref()            , Some("1") );
	assert_eq!( f.read("b.txt")                       , None      );
	assert_eq!( record::read(&f.target).expect("read"), None      );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.relation(), Some(Relation::Equal)                                );
	assert_eq!( f.bare_deploy()   , Some(c1             ), "the failed push didn't land" );
}



/// The process died during the deploy (E31): the record says `deploying`, the tree is anywhere. RECOVER
/// restores old.
//
#[ test ]
//
fn crash_during_deploy_restores_old()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );


	record::write
	(
		&f.target,
		Record
		{
			old  : c1               ,
			new  : c2               ,
			state: State::Deploying ,
		},

	).expect( "write" );


	record::recover( &f.target ).expect( "recover" );

	assert_eq!( f.tree_deploy()           , c1        );
	assert_eq!( f.read("a.txt").as_deref(), Some("1") );
}



/// A crash in the middle of the checkout: the new files are there, git's index doesn't know them yet.
/// RECOVER removes what the deploy added, and the directories it created, by name; an empty directory
/// that was there before (git can't track it, as `/etc/apt/preferences.d`) stays (spec §6.7 E58).
//
#[ test ]
//
fn restore_removes_only_what_the_deploy_added()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1"), ("dir/keep", "k")] );

	let c2 = f.dev_commit
	(
		&[c1],
		&[
			( "a.txt"        , "2" ) ,
			( "dir/keep"     , "k" ) ,
			( "dir/added"    , "n" ) ,
			( "new/deep/file", "n" ) ,
		],
	);

	// The deploy fetched c2 before it wrote the record.
	//
	let tree = git2::Repository::open( &f.target.git_dir ).expect( "git dir" );
	let odb  = tree.odb().expect( "odb" );
	let from = f.bare.odb().expect( "odb" );


	from

		.foreach( |oid|
		{
			let object = from.read( *oid ).expect( "read" );

			odb.write( object.kind(), object.data() ).expect( "write" );
			true
		})
		.expect( "copy the objects" );


	fs::create_dir( f.path("empty") ).expect( "an empty directory" );
	f.write( "a.txt"        , "2" );
	f.write( "dir/added"    , "n" );
	f.write( "new/deep/file", "n" );


	record::write
	(
		&f.target,
		Record
		{
			old  : c1               ,
			new  : c2               ,
			state: State::Deploying ,
		},

	).expect( "write" );


	record::recover( &f.target ).expect( "recover" );

	assert_eq!( f.tree_deploy(), c1 );
	assert_eq!( f.read("a.txt").as_deref(), Some("1") );
	assert!( f.path("empty").is_dir(), "the empty directory stays" );
	assert!( f.path("dir/keep").exists(), "old's files stay" );
	assert!( !f.path("dir/added").exists(), "the added file goes" );
	assert!( !f.path("new").exists(), "and the directories it was in" );
}



/// The deploy landed, but the `committed` state never ran (a crash, E37): RECOVER removes the record and
/// leaves the deploy.
//
#[ test ]
//
fn landed_deploy_kept()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );
	f.bare.reference( "refs/heads/deploy", c2, true, "test: the ref moved" ).expect( "move" );

	record::recover( &f.target ).expect( "recover" );

	assert_eq!( f.tree_deploy()                       , c2   );
	assert_eq!( record::read(&f.target).expect("read"), None );
	assert_eq!( sync(&f.target, &identity()).expect("sync").relation(), Some(Relation::Equal) );
}



/// A first push that fails leaves its files, but the tree counts as fresh again (E29): SYNC pushes
/// nothing, and the next first push deploys.
//
#[ test ]
//
fn failed_first_push_doesnt_land()
{
	let f  = Fixture::new();
	let c1 = f.dev_commit( &[], &[("a.txt", "1"), (".gitofish.yml", "permissions:\n  missing: 0644\n")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect_err( "a rule for a missing path fails" );

	assert_eq!( record::read(&f.target).expect("read"), None );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.relation(), None, "nothing to sync" );
	assert_eq!( f.bare_deploy()   , None, "nothing pushed"  );

	first_push( &f, &[("a.txt", "2")] );

	assert_eq!( f.read("a.txt").as_deref(), Some("2") );
}



/// A first deploy that crashed (E31): RECOVER forgets the branch, whatever the files are.
//
#[ test ]
//
fn crash_during_first_deploy_forgotten()
{
	let f  = Fixture::new();
	let c1 = f.dev_commit( &[], &[("a.txt", "1")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect( "deploy" );

	record::recover( &f.target ).expect( "recover" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.relation(), None );
	assert_eq!( f.bare_deploy()   , None );
}



/// The restore fails too (E30): the record stays and says so, and RECOVER tries again until it works.
//
#[ test ]
//
fn failed_restore_retried()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1"), ("dir/keep", "k")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2"), ("dir/keep", "k"), ("dir/new", "n")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );

	let dir = f.path( "dir" );

	fs::set_permissions( &dir, fs::Permissions::from_mode(0o550) ).expect( "chmod" );

	let failed = record::recover( &f.target );

	fs::set_permissions( &dir, fs::Permissions::from_mode(0o750) ).expect( "chmod back" );

	assert!( failed.is_err(), "dir/new can't be removed" );
	assert_eq!( record::read(&f.target).expect("read").map(|r| r.state), Some(State::RestoreFailed) );

	record::recover( &f.target ).expect( "recover again" );

	assert_eq!( f.tree_deploy()                       , c1   );
	assert_eq!( f.read("dir/new")                     , None );
	assert_eq!( record::read(&f.target).expect("read"), None );
}



/// The bare repo is at neither old nor new: changed by hand. RECOVER refuses, and keeps the record.
//
#[ test ]
//
fn bare_changed_by_hand_refused()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2")] );
	let c3 = f.dev_commit( &[c1], &[("a.txt", "3")] );

	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );
	f.bare.reference( "refs/heads/deploy", c3, true, "test: by hand" ).expect( "move" );

	let e = record::recover( &f.target ).expect_err( "refused" );

	assert!( format!("{e:#}").contains("changed by hand")    , "{e:#}" );
	assert!( record::read(&f.target).expect("read").is_some()          );
}
