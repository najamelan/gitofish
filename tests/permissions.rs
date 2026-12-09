//! FIX-PERMISSIONS (spec §2.2, Q64): the modes of `.gitofish.yml`, applied as the file owner after every
//! change to the tree, read from the commit, never following symlinks.
//
mod common;

use
{
	common            :: { gitmodules, identity, Fixture              } ,
	git2              :: Oid                                            ,
	libgitofish       :: { deploy, permissions::Rules, sync, Relation } ,
	pretty_assertions :: assert_eq                                      ,
	std               :: { fs, os::unix::fs::PermissionsExt           } ,
};


const RULES: &str = "permissions:\n  uploads: \"2770\"\n  config.php: \"0600\"\n  \"**/*.sh\": \"0700\"\n";


/// Without `.gitofish.yml`: the defaults of T3. Directories 2750, files 0640, 0750 with git's
/// executable bit. The root of the tree keeps the mode CREATE gave it.
//
#[ test ]
//
fn defaults()
{
	let f  = Fixture::new();
	let w1 = f.dev_commit( &[], &[("index.php", "x"), ("bin/run", "#!/bin/sh"), ("a/b/c.txt", "c")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );

	assert_eq!( f.mode( "index.php" ), 0o640  );
	assert_eq!( f.mode( "bin/run"   ), 0o750  );
	assert_eq!( f.mode( "bin"       ), 0o2750 );
	assert_eq!( f.mode( "a/b"       ), 0o2750 );
	assert_eq!( f.mode( ""          ), 0o2750 );
}



/// The rules apply, the last match wins, setgid is added to directories, and modes git doesn't track
/// make no server commit.
//
#[ test ]
//
fn rules_apply()
{
	let f     = Fixture::new();
	let rules = format!( "{RULES}  \"bin/keep.sh\": \"0750\"\n" );

	let w1 = f.dev_commit
	(
		&[],
		&[
			( ".gitofish.yml", &rules       ) ,
			( "uploads/.keep",  ""          ) ,
			( "config.php"   ,  "secret"    ) ,
			( "bin/run.sh"   ,  "#!/bin/sh" ) ,
			( "bin/keep.sh"  ,  "#!/bin/sh" ) ,
			( "index.php"    ,  "x"         ) ,
		],
	);

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);

	assert_eq!( f.mode( "uploads"     ), 0o2770                                    );
	assert_eq!( f.mode( "config.php"  ), 0o600                                     );
	assert_eq!( f.mode( "bin/run.sh"  ), 0o700                                     );
	assert_eq!( f.mode( "bin/keep.sh" ), 0o750 , "the last rule that matches wins" );
	assert_eq!( f.mode( "index.php"   ), 0o640                                     );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.relation() , Some(Relation::Equal) );
	assert_eq!( outcome.committed(), None                  );
}



/// A rule that is removed stops applying: its paths get the default again.
//
#[ test ]
//
fn removed_rule()
{
	let f = Fixture::new();

	let w1 = f.dev_commit
	(
		&[],
		&[
			( ".gitofish.yml", "permissions:\n  config.php: \"0600\"\n" ) ,
			( "config.php"   , "s"                                      ) ,
		],
	);

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);
	assert_eq!( f.mode("config.php"), 0o600 );

	let w2 = f.dev_commit( &[w1], &[("config.php", "s")] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "deploy" );
	assert_eq!( f.mode("config.php"), 0o640 );
}



/// The rules come from the commit, not from the tree: the runtime user may write to the tree, and
/// must not be able to change them.
//
#[ test ]
//
fn rules_from_the_commit()
{
	let f    = Fixture::new();
	let text = "permissions:\n  config.php: \"0600\"\n";
	let w1   = f.dev_commit( &[], &[(".gitofish.yml", text), ("config.php", "s")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );

	f.write( ".gitofish.yml", "permissions:\n  config.php: \"0755\"\n" );

	let rules = Rules::of_commit( &f.target.open().expect( "open" ), w1 ).expect( "rules" );

	assert_eq!( rules, Rules::parse( text ).expect("parse") );
}



/// A path that doesn't exist fails the deploy: the tree goes back to old, with old's permissions.
//
#[ test ]
//
fn missing_path_restores_old()
{
	let f = Fixture::new();

	let w1 = f.dev_commit
	(
		&[],
		&[
			( ".gitofish.yml", "permissions:\n  config.php: \"0600\"\n" ) ,
			( "config.php"   , "1"                                      ) ,
		],
	);

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);

	let w2 = f.dev_commit
	(
		&[w1],
		&[
			( ".gitofish.yml", "permissions:\n  config.php: \"0600\"\n  typo.php: \"0600\"\n" ) ,
			( "config.php"   , "2"                                                            ) ,
		],
	);

	let e = deploy( &f.target, &identity(), w1, w2 ).expect_err( "must fail" );

	assert!( format!( "{e:#}" ).contains("'typo.php' in .gitofish.yml doesn't exist"), "{e:#}" );
	assert!( format!( "{e:#}" ).contains("restored"), "{e:#}" );
	assert_eq!( f.read( "config.php" ).as_deref(), Some("1") );
	assert_eq!( f.mode("config.php"), 0o600 );
	assert_eq!( f.tree_deploy(), w1 );
}



/// An invalid file fails the deploy with a message that says why.
//
#[ test ]
//
fn invalid_file()
{
	for (text, message) in [
		( "permissions:\n  a: 2770\n"       , "quoted octal string" ) ,
		( "permissions:\n  a: \"4755\"\n"   , "setuid"              ) ,
		( "permissions:\n  a: \"0666\"\n"   , "write for others"    ) ,
		( "permissions:\n  ../a: \"0600\"\n", "relative"            ) ,
		( "permission:\n  a: \"0600\"\n"    , "unknown field"       ) ,
	]
	{
		let f  = Fixture::new();
		let w1 = f.dev_commit( &[], &[(".gitofish.yml", text), ("a", "")] );
		let e  = deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect_err( text );

		assert!( format!( "{e:#}" ).contains(message), "{text}: {e:#}" );
	}
}



/// One rule covers files and directories: on a directory, read gives search, and the owner keeps rwx.
//
#[ test ]
//
fn one_rule_for_files_and_directories()
{
	let f = Fixture::new();

	let w1 = f.dev_commit
	(
		&[],
		&[
			( ".gitofish.yml", "permissions:\n  \"**\": \"0640\"\n  private/**: \"0600\"\n" ) ,
			( "a/b.txt"      , "b"                                                          ) ,
			( "private/key"  , "k"                                                          ) ,
		],
	);

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );

	assert_eq!( f.mode( "a"           ), 0o2750 );
	assert_eq!( f.mode( "a/b.txt"     ), 0o640  );
	assert_eq!( f.mode( "private"     ), 0o2700 );
	assert_eq!( f.mode( "private/key" ), 0o600  );
}



/// Symlinks are never followed: a symlink in the tree to a file outside it leaves that file alone, even
/// with a rule that matches everything. A rule that names a symlink is an error.
//
#[ test ]
//
fn symlinks_not_followed()
{
	let f       = Fixture::new();
	let outside = f.dir.path().join( "outside" );

	fs::write( &outside, "x" ).expect( "outside" );
	fs::set_permissions( &outside, fs::Permissions::from_mode(0o644) ).expect( "chmod" );

	let w1 = f.dev_commit( &[], &[("index.php", "x")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);

	// A symlink appears on the server: SYNC records it.
	//
	std::os::unix::fs::symlink( &outside, f.path("link") ).expect( "symlink" );

	let synced = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "server commit" );

	let w2 = f.dev_commit
	(
		&[synced],
		&[
			( ".gitofish.yml", "permissions:\n  \"**\": \"0600\"\n" ) ,
			( "index.php"    , "x"                                  ) ,
			( "link"         , ""                                   ) ,
		],
	);

	// The developer's commit replaces the symlink with a file; make one with the symlink kept instead.
	//
	let tree = f.bare.find_commit( synced ).expect( "synced" ).tree().expect( "tree" );
	let link = tree.get_name( "link" ).expect( "link in the server commit" );


	let mut tb =

		f.bare.treebuilder( Some( &f.bare.find_commit(w2).expect( "w2" ).tree().expect( "tree" ) ) ).expect( "builder" );


	tb.insert( "link", link.id(), 0o120000 ).expect( "keep the symlink" );

	let sig = git2::Signature::now( "dev", "dev@test" ).expect( "sig" );


	let w2 = f

		.bare
		.commit
		(
			None                                                            ,
			&sig                                                            ,
			&sig                                                            ,
			"w2"                                                            ,
			&f.bare.find_tree( tb.write().expect("tree") ).expect( "tree" ) ,
			&[&f.bare.find_commit( synced ).expect( "parent" )]             ,
		)
		.expect( "commit" );


	deploy( &f.target, &identity(), synced, w2 ).expect( "deploy" );

	assert_eq!( fs::metadata( &outside ).expect( "outside" ).permissions().mode() & 0o7777, 0o644 );
	assert_eq!( f.mode("index.php"), 0o600 );

	// Naming it is an error.
	//
	f.move_bare(w2);

	let w3 = f.dev_commit
	(
		&[w2],
		&[
			( ".gitofish.yml", "permissions:\n  link: \"0700\"\n" ) ,
			( "index.php"    , "x"                                ) ,
		],
	);


	let mut tb =

		f.bare.treebuilder( Some( &f.bare.find_commit(w3).expect( "w3" ).tree().expect( "tree" ) ) ).expect( "builder" );


	tb.insert( "link", link.id(), 0o120000 ).expect( "keep the symlink" );


	let w3 = f

		.bare
		.commit
		(
			None                                                            ,
			&sig                                                            ,
			&sig                                                            ,
			"w3"                                                            ,
			&f.bare.find_tree( tb.write().expect("tree") ).expect( "tree" ) ,
			&[&f.bare.find_commit(w2).expect( "parent" )]                   ,
		)
		.expect( "commit" );


	let e = deploy( &f.target, &identity(), w2, w3 ).expect_err( "must fail" );

	assert!( format!( "{e:#}" ).contains("is a symlink"), "{e:#}" );
}



/// Rules reach into submodules.
//
#[ test ]
//
fn rules_in_submodules()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("secret.css", "s")], &[] );

	css.move_deploy(c1);

	let modules = gitmodules( &[("css", &css.name)] );

	let w1 = f.dev_commit_with
	(
		&[],
		&[
			( ".gitmodules"  , &modules                                      ) ,
			( ".gitofish.yml",  "permissions:\n  css/secret.css: \"0600\"\n" ) ,
		],
		&[("css", c1)],
	);

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );

	assert_eq!( f.mode("css/secret.css"), 0o600 );
}



/// A rule that sets the executable bit differently from the commit is a change on the server (Q63):
/// it is committed, and the developer merges it once.
//
#[ test ]
//
fn executable_bit_differs()
{
	let f = Fixture::new();

	let w1 = f.dev_commit
	(
		&[],
		&[
			( ".gitofish.yml", "permissions:\n  tool: \"0750\"\n" ) ,
			( "tool"         , "not a script"                     ) ,
		],
	);

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );

	assert_eq!( f.mode("tool"), 0o750 );
	assert_ne!( f.tree_deploy(), w1, "the deploy committed the executable bit" );
}
