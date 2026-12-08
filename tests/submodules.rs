//! Submodules (spec §2.2, H6): deploy, SYNC deepest first, added and removed submodules, rollback.
//
mod common;

use
{
	common            :: { gitmodules, identity, Fixture, Served } ,
	git2              :: { Oid, Repository                       } ,
	libgitofish       :: { deploy, sync, Relation                } ,
	pretty_assertions :: assert_eq                                 ,
	std               :: { fs, os::unix::fs::PermissionsExt      } ,
};



/// A website with the submodule `css` (repo `css-<n>`), deployed and pushed. Returns the submodule repo
/// and both commits.
//
fn website_with_css( f: &Fixture ) -> (Served, Oid, Oid)
{
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[( "style.css", "body{}" )], &[] );

	css.move_deploy(c1);

	let modules = gitmodules( &[("css", &css.name)] );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	(css, c1, w1)
}



/// The repo of the submodule at `path`, opened through its git dir as gitofish does.
//
fn submodule_repo( f: &Fixture, name: &str ) -> Repository
{
	Repository::open( f.target.git_dir.join( "modules" ).join(name) ).expect( "open submodule" )
}



/// H1 with a submodule: it is created under the parent's git dir, on the deploy branch, with the
/// gitolite remote, at the commit the superproject records.
//
#[ test ]
//
fn first_push_with_submodule()
{
	let f            = Fixture::new();
	let (css, c1, _) = website_with_css( &f );

	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("body{}") );

	let sub = submodule_repo( &f, "css" );

	assert_eq!( sub.refname_to_id( "refs/heads/deploy" ).expect("deploy"), c1                        );
	assert_eq!( sub.head().expect( "HEAD" ).name().ok()                  , Some("refs/heads/deploy") );

	assert_eq!
	(
		sub.find_remote( "gitolite" ).expect( "remote" ).url().ok(),
		Some( format!( "gitofish://gitolite/{}", css.name ).as_str() ),
	);

	// The tree's modes hold inside the submodule too (setgid from the tree, umask of the process).
	//
	assert_eq!( f.mode( "css" ) & 0o2000, 0o2000 );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.get( "css" ).map( |r| r.relation ), Some(Relation::Equal) );
	assert_eq!( outcome.relation(), Some(Relation::Equal) );
}



/// H6: the developer pushes the submodule repo, then the superproject with the new pointer.
//
#[ test ]
//
fn submodule_bump()
{
	let f             = Fixture::new();
	let (css, c1, w1) = website_with_css( &f );
	let c2            = css.commit( &[c1], &[( "style.css", "body{color:red}" )], &[] );

	css.move_deploy(c2);

	// Before the superproject's push, the submodule's bare repo is ahead: SYNC pushes nothing.
	//
	let outcome = sync( &f.target, &identity() ).expect( "pre-git sync" );

	assert_eq!( outcome.get( "css" ).map( |r| r.relation ), Some(Relation::Behind) );
	assert_eq!( css.deploy(), Some(c2) );

	let modules = gitmodules( &[("css", &css.name)] );
	let w2      = f.dev_commit_with( &[w1], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c2)] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "deploy" );
	f.move_bare(w2);

	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("body{color:red}") );
	assert_eq!( submodule_repo( &f, "css" ).refname_to_id( "refs/heads/deploy" ).expect("deploy"), c2 );

	let outcome = sync( &f.target, &identity() ).expect( "post-git sync" );

	assert!( outcome.repos.iter().all( |r| r.committed.is_none() && r.relation == Relation::Equal ), "{outcome:?}" );
}



/// The submodule commit doesn't have to be on any branch: it is fetched by hash.
//
#[ test ]
//
fn submodule_commit_on_no_branch()
{
	let f             = Fixture::new();
	let (css, c1, w1) = website_with_css( &f );
	let c2            = css.commit( &[c1], &[("style.css", "unbranched")], &[] );

	let modules = gitmodules( &[("css", &css.name)] );
	let w2      = f.dev_commit_with( &[w1], &[(".gitmodules", &modules)], &[("css", c2)] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "deploy" );

	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("unbranched") );
}



/// A server change inside the submodule: committed there first, then in the superproject, which
/// records the submodule's new commit. Both are pushed (spec §2.2 SYNC, deepest first).
//
#[ test ]
//
fn server_change_in_submodule()
{
	let f             = Fixture::new();
	let (css, c1, w1) = website_with_css( &f );

	f.write( "css/style.css", "hacked" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );
	let in_css  = outcome.get( "css" ).expect( "css" ).committed.expect( "a server commit in css" );
	let in_web  = outcome.committed().expect( "a server commit in the superproject" );

	assert_eq!( outcome.get( "css" ).map( |r| r.relation ), Some(Relation::Ahead) );
	assert_eq!( outcome.relation(), Some( Relation::Ahead ) );
	assert_eq!( css.deploy()      , Some( in_css          ) );
	assert_eq!( f.bare_deploy()   , Some( in_web          ) );

	// The superproject's commit points to the submodule's.
	//
	let tree = f.bare.find_commit( in_web ).expect( "commit" ).tree().expect( "tree" );

	assert_eq!( tree.get_path( "css".as_ref() ).expect( "gitlink" ).id(), in_css );
	assert_ne!( in_css, c1 );
	assert_ne!( in_web, w1 );
}



/// A submodule the new commit no longer has: its files and git dir are deleted.
//
#[ test ]
//
fn removed_submodule()
{
	let f          = Fixture::new();
	let (_, _, w1) = website_with_css( &f );
	let w2         = f.dev_commit_with( &[w1], &[("index.html", "v2")], &[] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "deploy" );
	f.move_bare(w2);

	assert!( !f.path( "css" ).exists()                        );
	assert!( !f.target.git_dir.join( "modules/css" ).exists() );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.repos.len(), 1    );
	assert_eq!( outcome.committed(), None );
}



/// A submodule added by a later push.
//
#[ test ]
//
fn added_submodule()
{
	let f  = Fixture::new();
	let w1 = f.dev_commit( &[], &[("index.html", "v1")] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "new")], &[] );

	css.move_deploy(c1);

	let modules = gitmodules( &[("css", &css.name)] );
	let w2      = f.dev_commit_with( &[w1], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c1)] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "deploy" );

	assert_eq!( f.read( "css/style.css" ).as_deref(), Some("new") );
}



/// A deploy that fails inside the submodule restores the superproject and the submodule.
//
#[ test ]
//
fn failed_deploy_in_submodule_restores_both()
{
	let f       = Fixture::new();
	let css     = f.add_repo( "css" );
	let c1      = css.commit( &[], &[("a.css", "1"), ("locked/keep", "k")], &[] );
	let modules = gitmodules( &[("css", &css.name)] );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules), ("index.html", "v1")], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "first deploy" );
	f.move_bare(w1);

	let c2 = css.commit( &[c1], &[("a.css", "2"), ("locked/keep", "k"), ("locked/new", "n")], &[] );
	let w2 = f.dev_commit_with( &[w1], &[(".gitmodules", &modules), ("index.html", "v2")], &[("css", c2)] );

	let locked = f.path( "css/locked" );

	fs::set_permissions( &locked, fs::Permissions::from_mode(0o550) ).expect( "chmod" );

	let result = deploy( &f.target, &identity(), w1, w2 );

	fs::set_permissions( &locked, fs::Permissions::from_mode(0o750) ).expect( "chmod back" );

	let e = result.expect_err( "the deploy must fail" );

	assert!( format!( "{e:#}" ).contains("restored"), "{e:#}" );
	assert_eq!( f.read( "index.html" ).as_deref(), Some("v1") );
	assert_eq!( f.read( "css/a.css" ).as_deref(), Some("1") );
	assert_eq!( f.read("css/locked/new"), None );
	assert_eq!( f.tree_deploy(), w1 );
	assert_eq!( submodule_repo( &f, "css" ).refname_to_id( "refs/heads/deploy" ).expect("deploy"), c1 );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert!( outcome.repos.iter().all( |r| r.committed.is_none() ), "{outcome:?}" );
}



/// Submodules of submodules.
//
#[ test ]
//
fn nested_submodules()
{
	let f      = Fixture::new();
	let inner  = f.add_repo( "inner" );
	let outer  = f.add_repo( "outer" );
	let i1     = inner.commit( &[], &[("deep.txt", "deep")], &[] );
	let o_mods = gitmodules( &[("inner", &inner.name)] );
	let o1     = outer.commit( &[], &[(".gitmodules", &o_mods)], &[("inner", i1)] );
	let w_mods = gitmodules( &[("outer", &outer.name)] );
	let w1     = f.dev_commit_with( &[], &[(".gitmodules", &w_mods)], &[("outer", o1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);
	outer.move_deploy(o1);
	inner.move_deploy(i1);

	assert_eq!( f.read( "outer/inner/deep.txt" ).as_deref(), Some("deep") );

	// A change deep down: three commits, deepest first, three pushes.
	//
	f.write( "outer/inner/deep.txt", "changed" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );
	let paths   = outcome.repos.iter().map( |r| r.path.as_str() ).collect::<Vec<_>>();

	assert_eq!( paths, vec!["outer/inner", "outer", ""] );
	assert!( outcome.repos.iter().all( |r| r.committed.is_some() && r.relation == Relation::Ahead ), "{outcome:?}" );
	assert_eq!( inner.deploy(), outcome.get( "outer/inner" ).and_then( |r| r.committed ) );
}



/// A submodule URL that doesn't lead to a gitolite repo is refused: the file owner only fetches
/// through gitolite.
//
#[ test ]
//
fn submodule_url_outside_gitolite()
{
	let f       = Fixture::new();
	let css     = f.add_repo( "css" );
	let c1      = css.commit( &[], &[("style.css", "x")], &[] );
	let path    = css.repo.path().display().to_string();
	let modules = format!( "[submodule \"css\"]\n\tpath = css\n\turl = {path}\n" );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules)], &[("css", c1)] );

	let e = deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect_err( "must refuse" );

	assert!( format!( "{e:#}" ).contains("doesn't lead to a gitolite repo"), "{e:#}" );
}
