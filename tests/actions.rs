//! Checks and actions around a deploy (spec §8): `on_deploy` in `.gitofish.yml`, the built-in entries,
//! what a change triggers, a failing check, the actions POST_GIT runs.
//!
//! The tests can't be root: the tree is a root tree owned by the current user (as in root_tree.rs). The
//! commands are `sh` and `sleep`; the built-in entries are tested with tables of the test's own, so that
//! nothing here reloads a service of the machine running it.
//
mod common;

use
{
	common            :: { identity, Fixture                                                           } ,
	git2              :: Oid                                                                             ,
	libgitofish       :: { actions::{ self, BuiltIn }, deploy, failure, permissions::TreeOwner, record } ,
	nix::unistd       :: { getgid, getuid                                                              } ,
	pretty_assertions :: assert_eq                                                                       ,
	std               :: { fs, path::PathBuf, time::Instant                                            } ,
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


/// A file outside the tree for commands to write to: a change in the tree would be a server change.
//
fn out( f: &Fixture ) -> PathBuf
{
	f.dir.path().join( "out" )
}


fn names( entries: &[actions::Entry] ) -> Vec<&str>
{
	entries.iter().map( |e| e.name.as_str() ).collect()
}


const SH: Option<&[&str]> = Some( &["sh", "-c", "true"] );


const TABLE: &[BuiltIn] =
&[
	BuiltIn
	{
		name : "first",
		when : &["first/**"],
		check: None,
		run  : SH,
		unit : None,
	},

	BuiltIn
	{
		name : "second"    ,
		when : &["second"] ,
		check: SH          ,
		run  : SH          ,
		unit : None        ,
	},

	BuiltIn
	{
		name : "absent"                              ,
		when : &["**"]                               ,
		check: None                                  ,
		run  : Some( &["no-such-program-gitofish"] ) ,
		unit : None                                  ,
	},

	BuiltIn
	{
		name : "nounit"                        ,
		when : &["**"]                         ,
		check: None                            ,
		run  : SH                              ,
		unit : Some( "no-such-unit-gitofish" ) ,
	},
];



/// Without `on_deploy`: the built-in entries, in order. `false` turns one off; an entry of the same
/// name replaces it, in its place; others follow, in the order written.
//
#[ test ]
//
fn built_in_entries_replaced_and_turned_off()
{
	let all = actions::parse( "permissions:\n  a: 0644\n", TABLE ).expect( "parse" );

	assert_eq!( names(&all), ["first", "second", "absent", "nounit"] );

	let text = "on_deploy:\n  mine: { run: sh -c true }\n  first: false\n  second: { run: [ sh, -c, \"echo a b\" ] }\n";
	let some = actions::parse( text, TABLE ).expect( "parse" );

	assert_eq!( names(&some), ["second", "absent", "nounit", "mine"] );
	assert_eq!( some[0].check, None, "replaced as a whole" );
	assert_eq!( some[0].run, Some(vec![ "sh".to_string(), "-c".into(), "echo a b".into() ])                            );
	assert_eq!( some[3].run, Some(vec![ "sh".to_string(), "-c".into(), "true".into()     ]), "a line, split on spaces" );
}



/// What `.gitofish.yml` can get wrong is an error, with the entry's name.
//
#[ test ]
//
fn mistakes_refused()
{
	for (text, wanted) in [
		( "on_deploy:\n  x: { run: a, typo: 1 }\n"           , "unknown field"                 ) ,
		( "on_deploy:\n  x: { when: [ a ] }\n"               , "needs a check, a run, or both" ) ,
		( "on_deploy:\n  x: { run: \"\" }\n"                 , "can't be empty"                ) ,
		( "on_deploy:\n  x: { run: [] }\n"                   , "can't be empty"                ) ,
		( "on_deploy:\n  x: { run: a, timeout: 0 }\n"        , "at least 1 second"             ) ,
		( "on_deploy:\n  x: false\n"                         , "there is none of that name"    ) ,
		( "on_deploy:\n  x: { run: a, when: [ \"../a\" ] }\n", "relative to the tree"          ) ,
		( "on_deploy: [ a ]\n", "must be a mapping" )                                            ,
	]
	{
		let e = format!( "{:#}", actions::parse(text, TABLE).expect_err(text) );

		assert!( e.contains(wanted), "{text}: {e}" );
	}
}



/// Only what a changed path triggers, and of the built-in entries only those installed. On the first
/// deploy, every path of the commit counts as changed.
//
#[ test ]
//
fn triggered_by_changed_paths()
{
	let f  = root_fixture();
	let w1 = f.dev_commit( &[]  , &[ ("first/a", "1"), ("other", "1")                  ] );
	let w2 = f.dev_commit( &[w1], &[ ("first/a", "1"), ("other", "2"), ("second", "1") ] );
	let w3 = f.dev_commit( &[w2], &[ ("first/a", "2"), ("other", "2"), ("second", "1") ] );

	let owner = f.target.owner;

	let plan = |old, new| names( &actions::plan(&f.bare, owner, old, new, TABLE).expect("plan") ).join(" ");

	assert_eq!( plan(Oid::ZERO_SHA1, w1), "first" , "the first deploy: every path; absent and nounit not installed" );
	assert_eq!( plan(w1            , w2), "second", "other has no entry"                                            );
	assert_eq!( plan(w2, w3), "first" );
}



/// A check that fails fails the deploy: old is restored, the push gets the check's output.
//
#[ test ]
//
fn failing_check_restores_old()
{
	let f   = root_fixture();
	let yml = "on_deploy:\n  gate:\n    when : [ a.conf ]\n    check: [ sh, -c, \"grep good a.conf || { echo not good; exit 3; }\" ]\n";

	let w1 = f.dev_commit( &[], &[(".gitofish.yml", yml), ("a.conf", "good\n")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "a good a.conf deploys" );
	f.move_bare(w1);

	let w2 = f.dev_commit( &[w1], &[(".gitofish.yml", yml), ("a.conf", "bad\n")] );
	let e  = format!( "{:#}", deploy(&f.target, &identity(), w1, w2).expect_err("rejected") );

	assert!
	(
		   e.contains( "the check of on_deploy 'gate' failed" )
		&& e.contains( "not good" )
		&& e.contains( "restored" ),
		"{e}",
	);

	assert_eq!( f.read("a.conf").as_deref(), Some("good\n") );
}



/// A command that takes too long is killed, and counts as failed.
//
#[ test ]
//
fn time_limit()
{
	let f   = root_fixture();
	let yml = "on_deploy:\n  slow: { check: sleep 30, timeout: 1 }\n";
	let w1  = f.dev_commit( &[], &[(".gitofish.yml", yml)] );

	let start = Instant::now();
	let e     = format!( "{:#}", deploy(&f.target, &identity(), Oid::ZERO_SHA1, w1).expect_err("killed") );

	assert!( e.contains("killed after 1 seconds"), "{e}"            );
	assert!( start.elapsed().as_secs() < 10      , "not waited for" );
}



/// The actions run in the tree, with the cleared environment and the commits of the deploy.
//
#[ test ]
//
fn actions_run_in_the_tree()
{
	let f   = root_fixture();
	let o   = out( &f );
	let yml = format!( "on_deploy:\n  record:\n    run: [ sh, -c, \"pwd > {0}; env | sort >> {0}\" ]\n", o.display() );

	let w1 = f.dev_commit( &[], &[( ".gitofish.yml", yml.as_str() )] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	actions::run( &f.target, Oid::ZERO_SHA1, w1, TABLE ).expect( "run" );

	let text  = fs::read_to_string( &o ).expect( "the action ran" );
	let lines = text.lines().collect::<Vec<_>>();
	let tree  = fs::canonicalize( &f.target.tree ).expect( "tree" );

	assert_eq!( lines[0], tree.to_str().expect("utf-8"), "in the tree" );
	assert!( lines.contains(&"GITOFISH_OLD="                      ), "{text}" );
	assert!( lines.contains(&format!("GITOFISH_NEW={w1}").as_str()), "{text}" );
	assert!( lines.contains(&format!("GITOFISH_REPO={}", f.target.name).as_str()), "{text}" );
	assert!( lines.contains(&"PATH=/usr/sbin:/usr/bin:/sbin:/bin"               ), "{text}" );
	assert!( !lines.iter().any(|l| l.starts_with( "HOME=" )), "cleared: {text}" );
}



/// A failed action fails nothing: the deploy is final, the others still run.
//
#[ test ]
//
fn failed_action_reported_others_run()
{
	let f = root_fixture();
	let o = out( &f );

	let yml = format!
	(
		"on_deploy:\n  broken: {{ run: [ sh, -c, \"exit 1\" ] }}\n  next: {{ run: [ touch, {} ] }}\n",
		o.display(),
	);

	let w1 = f.dev_commit( &[], &[( ".gitofish.yml", yml.as_str() )] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	actions::run( &f.target, Oid::ZERO_SHA1, w1, TABLE ).expect( "a failed action is no error" );

	assert!( o.exists(), "the next action ran" );
}



/// A program that isn't installed: a built-in entry is skipped (above), one from the file fails.
//
#[ test ]
//
fn missing_program_of_the_file_fails()
{
	let f  = root_fixture();
	let w1 = f.dev_commit( &[], &[( ".gitofish.yml", "on_deploy:\n  typo: { check: no-such-program-gitofish }\n" )] );

	let e = format!( "{:#}", deploy(&f.target, &identity(), Oid::ZERO_SHA1, w1).expect_err("fails") );

	assert!( e.contains("no program 'no-such-program-gitofish'"), "{e}" );
}


/// In a content tree, on_deploy fails the deploy (Q74): its file owner is shared by every site.
//
#[ test ]
//
fn refused_in_a_content_tree()
{
	let f  = Fixture::new();
	let w1 = f.dev_commit( &[], &[( ".gitofish.yml", "on_deploy:\n  x: { run: a }\n" )] );

	let e = format!( "{:#}", deploy(&f.target, &identity(), Oid::ZERO_SHA1, w1).expect_err("refused") );

	assert!( e.contains("only in the etc module"), "{e}" );
}



/// A deploy that landed, but whose `committed` state never ran (spec §6.1 E37): RECOVER doesn't run its
/// actions, it writes them down for the admin.
//
#[ test ]
//
fn actions_that_never_ran_reported()
{
	let f   = root_fixture();
	let o   = out( &f );
	let yml = format!( "on_deploy:\n  reload: {{ run: [ touch, {} ] }}\n", o.display() );
	let w1  = f.dev_commit( &[], &[( ".gitofish.yml", yml.as_str() )] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.bare.reference( "refs/heads/deploy", w1, true, "test: the ref moved" ).expect( "move" );

	record::recover( &f.target ).expect( "recover" );

	assert!( !o.exists(), "not run" );

	let text = failure::unrun_pending( &f.target ).expect( "written down" );

	assert!( text.contains("its actions never ran: reload"), "{text}" );
}



/// A unit that a built-in entry gives systemctl as a glob has its suffix: systemctl adds `.service` to a
/// name, not to a glob, and a glob that matches nothing succeeds. `php*-fpm` reloaded no PHP-FPM, without
/// an error (found in the VM). Reads the table only: runs nothing.
//
#[ test ]
//
fn built_in_glob_units_have_a_suffix()
{
	let globs: Vec<&str> = actions::BUILT_IN

		.iter()
		.filter_map( |b| b.run )
		.filter( |r| r.first() == Some( &"systemctl" ) )
		.flat_map( |r| r[1..].iter().copied() )
		.filter( |a| a.contains( ['*', '?', '['] ) )
		.collect();


	assert!( !globs.is_empty(), "php-fpm's unit is a glob" );

	for g in globs
	{
		assert!( g.ends_with(".service"), "{g}: a glob without its suffix matches nothing" );
	}
}
