//! `GTF_REMOVE_DOT_GIT` (spec §2.2 CREATE 3): no `.git` gitfile anywhere in the tree, and everything
//! still works, submodules included.
//
mod common;

use
{
	common            :: { gitmodules, identity, Fixture, Served } ,
	git2              :: { ObjectType, Oid                       } ,
	libgitofish       :: { deploy, sync, Relation                } ,
	pretty_assertions :: assert_eq                                 ,
	std               :: { fs, os::unix::fs::PermissionsExt      } ,
};



/// A fixture with `remove_dot_git`, and a website with the submodule `css`, deployed.
//
fn website() -> (Fixture, Served, Oid, Oid)
{
	let mut f = Fixture::new();

	f.target.remove_dot_git = true;

	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );

	css.move_deploy(c1);

	let modules = gitmodules( &[("css", &css.name)] );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	(f, css, c1, w1)
}



fn no_gitfiles( f: &Fixture )
{
	assert!( !f.path( ".git"     ).exists(), "tree/.git"     );
	assert!( !f.path( "css/.git" ).exists(), "tree/css/.git" );
}


/// The superproject's tree records `css` as a submodule, never as a directory of files.
//
fn gitlink( f: &Fixture, commit: Oid ) -> Oid
{
	let tree  = f.bare.find_commit( commit ).expect( "commit" ).tree().expect( "tree" );
	let entry = tree.get_path( "css".as_ref() ).expect( "css" );

	assert_eq!( entry.kind(), Some(ObjectType::Commit), "css must stay a gitlink" );
	entry.id()
}


#[ test ]
//
fn first_push_leaves_no_gitfile()
{
	let (f, _css, _, _) = website(); // `_` would drop it: no longer served

	no_gitfiles( &f );
	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("1") );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert!( outcome.repos.iter().all( |r| r.committed.is_none() && r.relation == Relation::Equal ), "{outcome:?}" );
}



#[ test ]
//
fn server_changes_without_gitfiles()
{
	let (f, css, _, _) = website();

	f.write( "new.html"     , "root"   );
	f.write( "css/style.css", "hacked" );
	f.write( "css/extra.css", "added"  );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );
	let in_css  = outcome.get( "css" ).and_then( |r| r.committed ).expect( "a commit in css" );
	let in_web  = outcome.committed().expect( "a commit in the superproject" );

	assert_eq!( css.deploy()         , Some(in_css) );
	assert_eq!( gitlink( &f, in_web ), in_css       );

	let tree = f.bare.find_commit( in_web ).expect( "commit" ).tree().expect( "tree" );

	assert!( tree.get_path( "new.html".as_ref() ).is_ok() );
	no_gitfiles( &f );

	let again = sync( &f.target, &identity() ).expect( "sync again" );

	assert!( again.repos.iter().all( |r| r.committed.is_none() ), "{again:?}" );
}



#[ test ]
//
fn bump_removed_and_added_without_gitfiles()
{
	let (f, css, c1, w1) = website();
	let modules          = gitmodules( &[("css", &css.name)] );

	let c2 = css.commit( &[c1], &[("style.css", "2")], &[] );
	let w2 = f.dev_commit_with( &[w1], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c2)] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "bump" );
	f.move_bare(w2);
	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("2") );
	no_gitfiles( &f );

	let w3 = f.dev_commit_with( &[w2], &[("index.html", "v3")], &[] );

	deploy( &f.target, &identity(), w2, w3 ).expect( "remove" );
	f.move_bare(w3);
	assert!( !f.path( "css" ).exists() );

	let w4 = f.dev_commit_with( &[w3], &[(".gitmodules", &modules), ("index.html", "v4")], &[("css", c1)] );

	deploy( &f.target, &identity(), w3, w4 ).expect( "add back" );
	f.move_bare(w4);
	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("1") );
	no_gitfiles( &f );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert!( outcome.repos.iter().all( |r| r.committed.is_none() ), "{outcome:?}" );
}



#[ test ]
//
fn failed_deploy_restores_without_gitfiles()
{
	let (f, css, c1, w1) = website();
	let modules          = gitmodules( &[("css", &css.name)] );
	let c2               = css.commit( &[c1], &[("style.css", "2"), ("locked/new", "n")], &[] );

	f.write( "css/locked/keep", "k" );

	// Commit the server file first, so the deploy starts from a clean tree.
	//
	let synced = sync( &f.target, &identity() ).expect( "sync" ).committed().expect( "server commit" );

	f.move_bare( synced );

	let locked = f.path( "css/locked" );

	fs::set_permissions( &locked, fs::Permissions::from_mode(0o550) ).expect( "chmod" );

	let w2     = f.dev_commit_with( &[synced, w1], &[(".gitmodules", &modules), ("index.html", "v2")], &[("css", c2)] );
	let result = deploy( &f.target, &identity(), synced, w2 );

	fs::set_permissions( &locked, fs::Permissions::from_mode(0o750) ).expect( "chmod back" );

	let e = result.expect_err( "must fail" );

	assert!( format!( "{e:#}" ).contains("restored"), "{e:#}" );
	assert_eq!( f.read( "index.html" ).as_deref(), Some("v1") );
	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("1") );
	no_gitfiles( &f );
}
