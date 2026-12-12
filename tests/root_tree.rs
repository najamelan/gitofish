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
	common            :: { identity, Fixture                                 } ,
	git2              :: Oid                                                   ,
	libgitofish       :: { deploy, permissions::{ Rules, TreeOwner }, record } ,
	nix::unistd       :: { getgid, getuid, Group, User                       } ,
	pretty_assertions :: assert_eq                                             ,
	std               :: { fs, os::unix::fs::PermissionsExt                  } ,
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

	assert_eq!( f.mode("a.conf"    ), 0o600 );
	assert_eq!( f.mode("run.sh"    ), 0o700 );
	assert_eq!( f.mode("sub"       ), 0o700 );
	assert_eq!( f.mode("sub/b.conf"), 0o600 );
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
			( "sudoers"      , "# s\n"       ) ,
			( "run.sh"       , "#!/bin/sh\n" ) ,
			( "dir/x"        , "x"           ) ,
			( "keep/y"       , "y"           ) ,
		],

	).expect( "deploy" );


	assert_eq!( f.mode("hosts"  ), 0o644                     );
	assert_eq!( f.mode("sudoers"), 0o440                     );
	assert_eq!( f.mode("run.sh" ), 0o644 , "modes are exact" );
	assert_eq!( f.mode("dir"    ), 0o755                     );
	assert_eq!( f.mode("keep"   ), 0o2750                    );
	assert_eq!( f.mode("keep/y" ), 0o644                     );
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

	assert_eq!( f.mode("cache" ), 0o644 );
	assert_eq!( f.mode("a.conf"), 0o600 );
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
		let e   = err( deploy_first(&f, &[(".gitofish.yml", &yml), ("a", "a")]) );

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
	let e = err( deploy_first(&f, &[(".gitofish.yml", "permissions:\n  a: 0640 root:shadow\n"), ("a", "a")]) );

	assert!( e.contains("owners can only be set in a tree that belongs to root"), "{e}" );
}


/// A literal rule must name a tracked path; an untracked file doesn't count.
//
#[ test ]
//
fn literal_must_be_tracked()
{
	let f = root_fixture();
	let e = err( deploy_first(&f, &[(".gitofish.yml", "permissions:\n  missing: 0644\n"), ("a", "a")]) );

	assert!( e.contains("'missing' in .gitofish.yml is not a tracked path"), "{e}" );
}



/// What the rules alone show is refused before the tree changes (spec §6.7 E44): the deploy record is
/// never written, the tree stays at old, nothing is restored.
//
#[ test ]
//
fn rules_checked_before_the_tree_changes()
{
	for yml in [
		"permissions:\n  a: 0640 nosuchuser-gitofish\n",
		"permissions:\n  missing: 0644\n",
		"permissions: [\n",
	]
	{
		let f  = root_fixture();
		let w1 = deploy_first( &f, &[("a", "1")] ).expect( "first deploy" );
		let w2 = f.dev_commit( &[w1], &[(".gitofish.yml", yml), ("a", "2"), ("b", "new")] );

		let e = format!( "{:#}", deploy(&f.target, &identity(), w1, w2).expect_err("refused") );

		assert!( !e.contains("restored"), "{yml}: refused before the checkout: {e}" );
		assert_eq!( f.read("a")    , Some("1".into()), "{yml}" );
		assert_eq!( f.read("b")    , None            , "{yml}" );
		assert_eq!( f.tree_deploy(), w1              , "{yml}" );
		assert_eq!( record::read(&f.target).expect("read"), None, "{yml}" );
	}
}



/// Restoring old whose rules name a user or group the server no longer has (spec §6.7 E45): the paths
/// of that rule keep their owner, everything else is set, and the restore succeeds.
//
#[ test ]
//
fn restore_keeps_the_owner_of_a_deleted_user()
{
	let f = root_fixture();

	f.write( "a", "a" );
	f.write( "b", "b" );


	let rules = Rules::parse( "permissions:\n  a: 0640 nosuchuser-gitofish\n  b: 0604 :nosuchgroup-gitofish\n" )

		.expect( "parse" );


	let tracked = ["a", "b"].into_iter().map( String::from ).collect();

	let e = format!( "{:#}", rules.apply(&f.target.tree, f.target.owner, &tracked, None).expect_err("a deploy fails") );

	assert!( e.contains("no user 'nosuchuser-gitofish'"), "{e}" );

	rules.apply_restoring( &f.target.tree, f.target.owner, &tracked, None ).expect( "a restore doesn't" );

	assert_eq!( f.mode("a"), 0o640 );
	assert_eq!( f.mode("b"), 0o604 );
}



/// A recorded rule goes at the end of the `permissions:` block, not of the file: `on_deploy:` may follow
/// (spec §6.7 E59). Appended to its end, the rule was an entry of `on_deploy`, and the next one a
/// duplicate key.
//
#[ test ]
//
fn recorded_under_permissions()
{
	let f   = root_fixture();
	let yml = "permissions:\n  \"**\": 0600\n\n# Reloads.\non_deploy:\n  mine: { when: [ a.conf ], run: [ sh, -c, \"true\" ] }\n";

	deploy_first( &f, &[(".gitofish.yml", yml), ("a.conf", "a")] ).expect( "deploy" );
	chmod( &f, "a.conf", 0o644 );

	assert_eq!
	(
		rules_after_sync(&f),
		"permissions:\n  \"**\": 0600\n\n  # Recorded by gitofish: changed on the server.\n  \"a.conf\": 0644\n\n# Reloads.\non_deploy:\n  mine: { when: [ a.conf ], run: [ sh, -c, \"true\" ] }\n",
	);

	assert!( nothing_to_sync(&f), "recorded once" );
}



/// `permissions: {}`, as the adoption writes for a tree with only the defaults, takes rules too.
//
#[ test ]
//
fn recorded_in_an_empty_block()
{
	let f = root_fixture();

	deploy_first( &f, &[( ".gitofish.yml", "# Mine.\npermissions: {}\n" ), ("a.conf", "a")] ).expect( "deploy" );
	chmod( &f, "a.conf", 0o644 );

	assert_eq!
	(
		rules_after_sync(&f),
		"# Mine.\npermissions:\n\n  # Recorded by gitofish: changed on the server.\n  \"a.conf\": 0644\n",
	);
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


	let e = format!( "{:#}", deploy(&f.target, &identity(), Oid::ZERO_SHA1, w1).expect_err("refused") );

	assert!(  e.contains("a tree that belongs to root can't have them"), "{e}" );
	assert!( !f.path("css/style.css").exists()                                 );
}



// ---- Owners and modes changed on the server (spec §7.5) ------------------------------------------


fn chmod( f: &Fixture, file: &str, mode: u32 )
{
	fs::set_permissions( f.path(file), fs::Permissions::from_mode(mode) ).expect( "chmod" );
}


/// `.gitofish.yml` in the commit sync made.
//
fn rules_after_sync( f: &Fixture ) -> String
{
	let outcome = libgitofish::sync( &f.target, &identity() ).expect( "sync" );
	let commit  = outcome.committed().expect( "a server commit" );

	f.files_of( &f.bare, commit ).into_iter().find( |(p, _)| p == ".gitofish.yml" ).expect( ".gitofish.yml" ).1
}


fn nothing_to_sync( f: &Fixture ) -> bool
{
	libgitofish::sync( &f.target, &identity() ).expect( "sync" ).committed().is_none()
}



/// A mode changed on the server: an exact rule is appended in the server commit, once.
//
#[ test ]
//
fn mode_change_recorded()
{
	let f = root_fixture();

	deploy_first( &f, &[("a.conf", "a"), ("sub/b.conf", "b")] ).expect( "deploy" );

	assert!( nothing_to_sync(&f), "a tree as declared: no commit" );

	chmod( &f, "a.conf", 0o644 );
	chmod( &f, "sub"   , 0o755 );

	let rules = rules_after_sync( &f );

	assert_eq!
	(
		rules,
		"permissions:\n  # Recorded by gitofish: changed on the server.\n  \"a.conf\": 0644\n  \"sub\": 0755\n",
	);

	assert!( nothing_to_sync(&f), "recorded once" );
}



/// The developer removes the recorded line: the next deploy puts the declared mode back, and the tree
/// agrees with its rules again.
//
#[ test ]
//
fn recorded_then_reverted()
{
	let f   = root_fixture();
	let yml = "# /etc\npermissions:\n    \"**\": 0644   # most files\n";

	deploy_first( &f, &[(".gitofish.yml", yml), ("a.conf", "a")] ).expect( "deploy" );

	chmod( &f, "a.conf", 0o600 );

	let rules = rules_after_sync( &f );

	assert_eq!
	(
		rules,
		format!("{yml}\n    # Recorded by gitofish: changed on the server.\n    \"a.conf\": 0600\n") ,
		"indentation and comments kept"                                                              ,
	);

	let server = f.bare_deploy().expect( "pushed" );
	let w2     = f.dev_commit( &[server], &[(".gitofish.yml", yml), ("a.conf", "a")] );

	deploy( &f.target, &identity(), server, w2 ).expect( "deploy the revert" );

	assert_eq!( f.mode("a.conf"), 0o644 );
	f.move_bare(w2);
	assert!( nothing_to_sync(&f) );
}



/// A file created on the server: committed with its rule when its mode isn't the default.
//
#[ test ]
//
fn new_file_recorded()
{
	let f = root_fixture();

	deploy_first( &f, &[("a.conf", "a")] ).expect( "deploy" );

	f.write( "open.conf", "o" );
	chmod( &f, "open.conf", 0o644 );
	f.write( "closed.conf", "c" );
	chmod( &f, "closed.conf", 0o600 );

	let rules = rules_after_sync( &f );

	assert!(  rules.contains("\"open.conf\": 0644"), "{rules}"                            );
	assert!( !rules.contains("closed.conf"        ), "the default needs no rule: {rules}" );
}



/// A mode a rule can't express fails the sync: setuid, write for others.
//
#[ test ]
//
fn unexpressible_mode_refused()
{
	for mode in [0o4755, 0o666, 0o2644]
	{
		let f = root_fixture();

		deploy_first( &f, &[("a.conf", "a")] ).expect( "deploy" );
		chmod( &f, "a.conf", mode );

		let e = format!( "{:#}", libgitofish::sync(&f.target, &identity()).expect_err("refused") );

		assert!( e.contains("can't express it"), "{mode:o}: {e}" );
	}
}


/// A `.gitofish.yml` broken on the server: the changes are committed, nothing is appended, no failure.
//
#[ test ]
//
fn broken_rules_not_appended()
{
	let f = root_fixture();

	deploy_first( &f, &[("a.conf", "a")] ).expect( "deploy" );

	f.write( ".gitofish.yml", "permissions: [\n" );
	chmod( &f, ".gitofish.yml", 0o600 );
	chmod( &f, "a.conf"       , 0o644 );

	assert_eq!( rules_after_sync(&f), "permissions: [\n" );
}



/// A group changed on the server, when the test's user is in a second group to change to.
//
#[ test ]
//
fn group_change_recorded()
{
	let Some( other ) = nix::unistd::getgroups().expect( "getgroups" ).into_iter().find( |g| *g != getgid() )

	else
	{
		eprintln!( "skipped: the test's user is in one group only" );
		return;
	};


	let name = Group::from_gid( other ).expect( "getgrgid" ).expect( "group" ).name;
	let f    = root_fixture();

	deploy_first( &f, &[("a.conf", "a")] ).expect( "deploy" );

	nix::unistd::chown( &f.path("a.conf"), None, Some(other) ).expect( "chgrp" );

	let rules = rules_after_sync( &f );

	assert!( rules.contains(&format!("\"a.conf\": 0600 :{name}")), "{rules}" );
}



/// A file deleted on the server takes its rule with it, written by the developer or recorded: the next
/// deploy would fail on a rule for a path that isn't tracked. Other rules and comments stay.
//
#[ test ]
//
fn deleted_file_rule_removed()
{
	let f   = root_fixture();
	let yml = "permissions:\n  \"**\": 0644   # most\n  a.conf: 0640 # gone soon\n  b.conf: 0600\n";

	deploy_first( &f, &[(".gitofish.yml", yml), ("a.conf", "a"), ("b.conf", "b")] ).expect( "deploy" );

	fs::remove_file( f.path("a.conf") ).expect( "rm" );

	assert_eq!( rules_after_sync(&f), "permissions:\n  \"**\": 0644   # most\n  b.conf: 0600\n" );

	// The developer merges, and deploys on top.
	//
	let server = f.bare_deploy().expect( "pushed" );
	let synced = f.files_of( &f.bare, server ).into_iter().find( |(p, _)| p == ".gitofish.yml" ).expect( "yml" ).1;
	let w2     = f.dev_commit( &[server], &[(".gitofish.yml", &synced), ("b.conf", "b2")] );

	deploy( &f.target, &identity(), server, w2 ).expect( "the deploy after it" );
}



// ---- Validators (spec §7.7) -----------------------------------------------------------------------


fn installed( programs: &[&str] ) -> bool
{
	let found = programs.iter().any( |p| std::path::Path::new(p).exists() );

	if !found { eprintln!( "skipped: none of {programs:?} is installed" ) }

	found
}



/// A broken `sudoers` fails the deploy, and the tree is back at the old commit.
//
#[ test ]
//
fn broken_sudoers_rejected()
{
	if !installed( &["/usr/sbin/visudo", "/usr/bin/visudo"] )
	{
		return;
	}


	let f  = root_fixture();
	let ok = "root ALL=(ALL:ALL) ALL\n";

	let w1 = deploy_first( &f, &[("sudoers", ok)] ).expect( "a valid sudoers deploys" );
	let w2 = f.dev_commit( &[w1], &[( "sudoers", "root ALL=(ALL:ALL ALL\n" )] );

	let e = format!( "{:#}", deploy(&f.target, &identity(), w1, w2).expect_err("rejected") );

	assert!
	(
		   e.contains( "the sudoers validator rejected" )
		&& e.contains( "restored" ),
		"{e}",
	);

	assert_eq!( fs::read_to_string(f.path("sudoers")).expect("read"), ok );
	assert_eq!( f.mode("sudoers"), 0o600, "with the old commit's mode" );
}



/// The same for `ssh/sshd_config`. The test's config names its own host key: `sshd -t` needs one.
//
#[ test ]
//
fn broken_sshd_config_rejected()
{
	if !installed( &["/usr/sbin/sshd", "/usr/bin/sshd"] ) { return }

	let f   = root_fixture();
	let key = f.dir.path().join( "host_key" );


	let made = std::process::Command::new( "ssh-keygen" )

		.args  (  ["-q", "-t", "ed25519", "-N", "", "-f"] )
		.arg   ( &key                                     )
		.status()
		.expect( "ssh-keygen" );


	assert!( made.success() );

	let ok = format!( "HostKey {}\n", key.display() );

	let w1 = deploy_first( &f, &[("ssh/sshd_config", &ok)] ).expect( "a valid sshd_config deploys" );
	let w2 = f.dev_commit( &[w1], &[( "ssh/sshd_config", &format!( "{ok}Portx 22\n" ) )] );

	let e = format!( "{:#}", deploy(&f.target, &identity(), w1, w2).expect_err("rejected") );

	assert!
	(
		   e.contains( "the sshd validator rejected" )
		&& e.contains( "Portx" ),
		"{e}",
	);

	assert_eq!( fs::read_to_string(f.path("ssh/sshd_config")).expect("read"), ok );
}



/// A path with a rule of its own changed on the server: its line is replaced by the recorded one, not
/// duplicated (the rules are a YAML mapping: a key twice doesn't parse).
//
#[ test ]
//
fn recorded_rule_replaces_its_own()
{
	let f   = root_fixture();
	let yml = "permissions:\n  \"**\": 0644\n  b.conf: 0640 # mine\n  c.conf: 0600\n";

	deploy_first( &f, &[(".gitofish.yml", yml), ("b.conf", "b"), ("c.conf", "c")] ).expect( "deploy" );

	chmod( &f, "b.conf", 0o644 );

	assert_eq!
	(
		rules_after_sync(&f),
		"permissions:\n  \"**\": 0644\n  c.conf: 0600\n\n  # Recorded by gitofish: changed on the server.\n  \"b.conf\": 0644\n",
	);
}
