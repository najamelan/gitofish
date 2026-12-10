//! Claims (spec §2.2 DEPLOY 2, Q65): a repo is checked out in one place only.
//
mod common;

use
{
	common            :: { gitmodules, identity, own_group, Fixture, Served } ,
	git2              :: Oid                                                  ,
	libgitofish       :: { deploy, sync, transport, Target                  } ,
	pretty_assertions :: assert_eq                                            ,
};



/// A tree of its own for `served`, next to the fixture's, sharing its claims.
//
fn tree_of( f: &Fixture, served: &Served ) -> Target
{
	let name = served.name.clone();

	Target
	{
		tree          : f.dir.path().join( format!("tree-{name}") )     ,
		git_dir       : f.dir.path().join( format!("git/{name}.git") )  ,
		branch        : "deploy".into()                                 ,
		runtime_group : Some( own_group() )                             ,
		remove_dot_git: false                                           ,
		remote_url    : transport::url( &name )                         ,
		lock          : f.dir.path().join( format!("git/{name}.lock") ) ,
		lock_timeout  : std::time::Duration::from_secs(600)             ,
		claims        : f.target.claims.clone()                         ,
		owner         : libgitofish::permissions::TreeOwner::Content    ,
		name                                                            ,
	}
}



fn claim_of( f: &Fixture, repo: &str ) -> Option<String>
{
	std::fs::read_to_string( f.target.claims.join(repo) ).ok().map( |s| s.trim().to_string() )
}


/// The first deploy claims the superproject and its submodules, by submodule name.
//
#[ test ]
//
fn deploy_claims()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );
	let w1  = f.dev_commit_with( &[], &[( ".gitmodules", &gitmodules( &[("css", &css.name)] ) )], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );

	assert_eq!( claim_of(&f, &f.target.name).as_deref(), Some(f.target.name.as_str()          ) );
	assert_eq!( claim_of(&f, &css.name)                , Some(format!("{}/css", f.target.name)) );
}


/// One repo as two submodules of one tree: refused.
//
#[ test ]
//
fn same_repo_twice_in_a_tree()
{
	let f       = Fixture::new();
	let css     = f.add_repo( "css" );
	let c1      = css.commit( &[], &[("style.css", "1")], &[] );
	let modules = gitmodules( &[("a", &css.name), ("b", &css.name)] );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules)], &[("a", c1), ("b", c1)] );
	let e       = deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains("checked out in one place only"), "{e:#}" );
}



/// A submodule repo deployed as a tree of its own as well: refused. Once the submodule is removed, its
/// repo is free and can be deployed on its own.
//
#[ test ]
//
fn submodule_repo_deployed_on_its_own()
{
	let f       = Fixture::new();
	let css     = f.add_repo( "css" );
	let c1      = css.commit( &[], &[("style.css", "1")], &[] );
	let modules = gitmodules( &[("css", &css.name)] );
	let w1      = f.dev_commit_with( &[], &[(".gitmodules", &modules)], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy website" );
	f.move_bare(w1);

	let own = tree_of( &f, &css );
	let e   = deploy( &own, &identity(), Oid::ZERO_SHA1, c1 ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains(&format!("checked out at '{}/css'", f.target.name)), "{e:#}" );
	assert!( !own.tree.exists(), "nothing created" );

	let w2 = f.dev_commit_with( &[w1], &[("index.html", "no more css")], &[] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "remove the submodule" );

	assert_eq!( claim_of(&f, &css.name), None );

	deploy( &own, &identity(), Oid::ZERO_SHA1, c1 ).expect( "now css is free" );
}



/// A deployed repo can't become a submodule of another tree.
//
#[ test ]
//
fn deployed_repo_as_submodule()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );

	deploy( &tree_of(&f, &css), &identity(), Oid::ZERO_SHA1, c1 ).expect( "deploy css" );

	let w1 = f.dev_commit_with( &[], &[( ".gitmodules", &gitmodules( &[("css", &css.name)] ) )], &[("css", c1)] );
	let e  = deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains("checked out in one place only"), "{e:#}" );
}



/// Moving a submodule to another path keeps its name, and so its claim.
//
#[ test ]
//
fn moved_submodule()
{
	let f   = Fixture::new();
	let css = f.add_repo( "css" );
	let c1  = css.commit( &[], &[("style.css", "1")], &[] );
	let w1  = f.dev_commit_with( &[], &[( ".gitmodules", &gitmodules( &[("css", &css.name)] ) )], &[("css", c1)] );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, w1 ).expect( "deploy" );
	f.move_bare(w1);

	let moved = format!( "[submodule \"css\"]\n\tpath = assets/css\n\turl = ../{}\n", css.name );
	let w2    = f.dev_commit_with( &[w1], &[(".gitmodules", &moved)], &[("assets/css", c1)] );

	deploy( &f.target, &identity(), w1, w2 ).expect( "move" );
	f.move_bare(w2);

	assert_eq!( f.read("assets/css/style.css").as_deref(), Some("1"                             ) );
	assert_eq!( claim_of(&f, &css.name)                  , Some(format!("{}/css", f.target.name)) );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert!( outcome.repos.iter().all(|r| r.committed.is_none()), "{outcome:?}" );
}
