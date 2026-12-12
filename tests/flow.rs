//! SYNC, CREATE and DEPLOY on one repo without submodules (spec §2.2, scenarios H1–H5 of §2.3).
//
mod common;

use
{
	common            :: { identity, locked_dir, unlock, Fixture                                      } ,
	git2              :: Oid                                                                            ,
	libgitofish       :: { deploy, lock::{ self, Holder }, sync, sync::MESSAGE, sync_locked, Relation } ,
	pretty_assertions :: assert_eq                                                                      ,
	std               :: { fs, os::unix::fs::PermissionsExt, process::Command, thread                 } ,
};


/// How long the tests wait for a lock at most.
//
const LIMIT: std::time::Duration = std::time::Duration::from_secs(600);


/// Deploy a first commit and complete the push, as H1. Returns the commit.
//
fn first_push( f: &Fixture, files: &[(&str, &str)] ) -> Oid
{
	let c1 = f.dev_commit( &[], files );

	deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect( "first deploy" );
	f.move_bare(c1);

	c1
}


fn owned( files: &[(&str, &str)] ) -> Vec<(String, String)>
{
	files.iter().map( |(p, c)| ( p.to_string(), c.to_string() ) ).collect()
}


/// Before the first push there is no tree: SYNC does nothing (SYNC step 1).
//
#[ test ]
//
fn sync_without_tree()
{
	let f       = Fixture::new();
	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.committed(), None );
	assert_eq!( outcome.relation() , None );
	assert!( !f.target.tree.exists() );
}



/// H1: the first push creates the tree with a separate git dir and checks out the commit.
//
#[ test ]
//
fn first_push_creates_the_tree()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1"), ("lib/a.php", "a")] );

	assert_eq!( f.read("index.html").as_deref(), Some("v1") );
	assert_eq!( f.read("lib/a.php" ).as_deref(), Some("a" ) );
	assert_eq!( f.tree_deploy()                , c1         );

	// The git dir is kept apart; the tree only has a gitfile pointing to it (§91 X-13).
	//
	assert!(  f.target.git_dir.join("HEAD").is_file() );
	assert!( !f.target.git_dir.join(".git").exists()  );

	let gitfile = f.read( ".git" ).expect( "gitfile" );
	assert_eq!( gitfile.trim_end().trim_end_matches('/'), format!("gitdir: {}", f.target.git_dir.display()) );

	// HEAD is on the deploy branch, whose upstream is the gitolite remote (§91 X-4).
	//
	let repo = f.target.open().expect( "open" );

	assert_eq!( repo.head().expect("HEAD").name().ok(), Some("refs/heads/deploy") );
	assert_eq!( repo.config().expect("config").get_string("branch.deploy.remote").expect("upstream"), "gitolite" );

	// The tree directory: setgid, group-readable, nothing for others (spec §5.4).
	//
	assert_eq!( fs::metadata( &f.target.tree ).expect( "tree" ).permissions().mode() & 0o7777, 0o2750 );
}



/// CREATE accepts an empty, pre-created tree and keeps its modes.
//
#[ test ]
//
fn first_push_into_empty_dir()
{
	let f = Fixture::new();

	fs::create_dir( &f.target.tree ).expect( "mkdir" );
	fs::set_permissions( &f.target.tree, fs::Permissions::from_mode(0o2770) ).expect( "chmod" );

	first_push( &f, &[("index.html", "v1")] );

	assert_eq!( f.read("index.html").as_deref(), Some("v1") );
	assert_eq!( fs::metadata( &f.target.tree ).expect( "tree" ).permissions().mode() & 0o7777, 0o2770 );
}


/// CREATE refuses a tree that has files in it: gitofish never deploys over files it doesn't know.
//
#[ test ]
//
fn first_push_refuses_non_empty_dir()
{
	let f = Fixture::new();

	f.write( "precious.txt", "mine" );

	let c1 = f.dev_commit( &[], &[("index.html", "v1")] );
	let e  = deploy( &f.target, &identity(), Oid::ZERO_SHA1, c1 ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains("not empty"), "{e:#}" );
	assert_eq!( f.read("precious.txt").as_deref(), Some("mine") );
	assert!( !f.target.git_dir.exists() );
}


/// H2: SYNC on an unchanged tree commits and pushes nothing.
//
#[ test ]
//
fn sync_unchanged()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.committed(), None                  );
	assert_eq!( outcome.relation() , Some(Relation::Equal) );
	assert_eq!( f.bare_deploy()    , Some(c1             ) );
}



/// H3: a server change is committed, with new, modified and deleted files, and pushed (P2, P3).
//
#[ test ]
//
fn sync_commits_and_pushes_server_changes()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1"), ("gone.txt", "x"), ("keep.txt", "k")] );

	f.write( "index.html"  , "hacked" );
	f.write( "dir/evil.php", "evil"   );
	fs::remove_file( f.path("gone.txt") ).expect( "rm" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );
	let commit  = outcome.committed().expect( "a server commit" );

	assert_eq!( outcome.relation(), Some(Relation::Ahead) );
	assert_eq!( f.bare_deploy()   , Some(commit         ) );
	assert_eq!( f.tree_deploy()   , commit                );

	let repo = f.target.open().expect( "open" );
	let c    = repo.find_commit( commit ).expect( "commit" );

	assert_eq!( c.message().ok()               , Some(MESSAGE  ) );
	assert_eq!( c.author().name().ok()         , Some("content") );
	assert_eq!( c.parent_id(0).expect("parent"), c1              );

	assert_eq!
	(
		f.files_of(&repo, commit)                                                       ,
		owned(&[("dir/evil.php", "evil"), ("index.html", "hacked"), ("keep.txt", "k")]) ,
	);

	// Synced: a second SYNC finds nothing.
	//
	let again = sync( &f.target, &identity() ).expect( "sync again" );

	assert_eq!( again.committed(), None                  );
	assert_eq!( again.relation() , Some(Relation::Equal) );
}



/// SYNC respects .gitignore, like `git add --all` (P2). Ignored paths are a blind spot: see the
/// .gitignore note in TODO.md.
//
#[ test ]
//
fn sync_ignores_ignored_files()
{
	let f = Fixture::new();
	first_push( &f, &[(".gitignore", "uploads/\n"), ("index.html", "v1")] );

	f.write( "uploads/photo.jpg", "jpg" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.committed(), None );
}



/// H4: a fast-forward push updates, adds and removes files.
//
#[ test ]
//
fn deploy_fast_forward()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1"), ("old.txt", "o")] );
	let c2 = f.dev_commit( &[c1], &[("index.html", "v2"), ("new/file.txt", "n")] );

	sync( &f.target, &identity() ).expect( "pre-git sync" );
	deploy( &f.target, &identity(), c1, c2 ).expect( "deploy" );
	f.move_bare(c2);

	assert_eq!( f.read("index.html"  ).as_deref(), Some("v2") );
	assert_eq!( f.read("new/file.txt").as_deref(), Some("n" ) );
	assert_eq!( f.read("old.txt")                , None       );
	assert_eq!( f.tree_deploy()                  , c2         );

	let outcome = sync( &f.target, &identity() ).expect( "post-git sync" );

	assert_eq!( outcome.committed(), None                  );
	assert_eq!( outcome.relation() , Some(Relation::Equal) );
}



/// Files that change between SYNC and the deploy are committed, and the push fails (as H5): nothing
/// is deployed over them, and POST_GIT's SYNC pushes the server commit.
//
#[ test ]
//
fn deploy_refuses_late_server_changes()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );
	let c2 = f.dev_commit( &[c1], &[("index.html", "v2")] );

	sync( &f.target, &identity() ).expect( "pre-git sync" );

	f.write( "index.html", "late change" );

	let e = deploy( &f.target, &identity(), c1, c2 ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains("changed on the server"), "{e:#}" );
	assert_eq!( f.read("index.html").as_deref(), Some("late change") );

	// The push failed: the bare repo stays at c1. POST_GIT pushes the server commit.
	//
	let outcome = sync( &f.target, &identity() ).expect( "post-git sync" );

	assert_eq!( outcome.relation(), Some(Relation::Ahead) );
	assert_eq!( f.bare_deploy(), Some(f.tree_deploy()) );
	assert_ne!( f.tree_deploy(), c1 );
}



/// A deploy that fails after it started changing the tree restores old (P8, §91 X-15).
///
/// The failure: a directory the file owner can't write to, so the checkout fails halfway, after it
/// already changed `a.txt` (libgit2 checks files out in path order).
//
#[ test ]
//
fn failed_deploy_restores_old()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("a.txt", "1")] );
	let c2 = f.dev_commit( &[c1], &[("a.txt", "2"), ("locked/new", "n")] );

	// An empty folder the file owner can't write to, made on the server: git doesn't see it, the checkout
	// fails in it. (A tracked path with that mode would fail SYNC: no rule can express it.)
	//
	let locked = locked_dir( &f, "locked" );

	sync( &f.target, &identity() ).expect( "pre-git sync" );

	let result = deploy( &f.target, &identity(), c1, c2 );

	unlock( &locked );

	let e = result.expect_err( "the deploy must fail" );

	assert!( format!("{e:#}").contains("restored"), "{e:#}" );
	assert_eq!( f.read("a.txt").as_deref(), Some("1") );
	assert_eq!( f.read("locked/new"), None );
	assert_eq!( f.tree_deploy(), c1 );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.committed(), None                  );
	assert_eq!( outcome.relation() , Some(Relation::Equal) );
}



/// DEPLOY refuses to run when the tree isn't where the bare repo is: SYNC under the same lock should
/// have made it so (P6).
//
#[ test ]
//
fn deploy_refuses_tree_not_at_old()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );
	let c2 = f.dev_commit( &[c1], &[("index.html", "v2")] );
	let c3 = f.dev_commit( &[c2], &[("index.html", "v3")] );

	let e = deploy( &f.target, &identity(), c2, c3 ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains("not at"), "{e:#}" );
	assert_eq!( f.read("index.html").as_deref(), Some("v1") );
}


/// The bare repo ahead of the tree (normal for submodules, H6): SYNC pushes nothing.
//
#[ test ]
//
fn sync_behind_pushes_nothing()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );
	let c2 = f.dev_commit( &[c1], &[("index.html", "v2")] );

	f.move_bare(c2);

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.relation(), Some(Relation::Behind) );
	assert_eq!( f.bare_deploy()   , Some(c2              ) );
	assert_eq!( f.tree_deploy()   , c1                     );
}



/// The bare repo diverged from the tree: SYNC force-pushes, the deployed files are the truth (P3).
//
#[ test ]
//
fn sync_diverged_force_pushes()
{
	let f     = Fixture::new();
	let c1    = first_push( &f, &[("index.html", "v1")] );
	let other = f.dev_commit( &[c1], &[("index.html", "not deployed")] );

	f.move_bare( other );
	f.write( "index.html", "server change" );

	let outcome = sync( &f.target, &identity() ).expect( "sync" );

	assert_eq!( outcome.relation()             , Some(Relation::Diverged) );
	assert_eq!( f.bare_deploy()                , Some(f.tree_deploy()   ) );
	assert_eq!( f.read("index.html").as_deref(), Some("server change"   ) );
}



/// SYNC refuses a tree that is not on the deploy branch (P6).
//
#[ test ]
//
fn sync_refuses_tree_off_branch()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );

	f.target.open().expect( "open" ).set_head_detached(c1).expect( "detach" );

	let e = sync( &f.target, &identity() ).expect_err( "must refuse" );

	assert!( format!("{e:#}").contains("not on branch"), "{e:#}" );
}



/// libgit2 reads no configuration but the repo's own: not the system's, not the user's
/// (`isolate_from_git_config`).
//
#[ test ]
//
fn no_config_outside_the_repo()
{
	let f = Fixture::new();
	first_push( &f, &[("index.html", "v1")] );

	let config  = f.target.open().expect( "open" ).config().expect( "config" );
	let mut all = config.entries( None ).expect( "entries" );

	while let Some( entry ) = all.next()
	{
		let entry = entry.expect( "entry" );

		assert!
		(
			matches!(entry.level(), git2::ConfigLevel::Local | git2::ConfigLevel::Worktree | git2::ConfigLevel::App),
			"{:?} from {:?}" ,
			entry.name()     ,
			entry.level()    ,
		);
	}
}



/// The installer's commit (spec §3.6): its own message, under the lock, which it leaves free.
//
#[ test ]
//
fn sync_locked_commits_with_its_message()
{
	let f  = Fixture::new();
	let c1 = first_push( &f, &[("index.html", "v1")] );

	f.write( "index.html", "installer" );

	let outcome = sync_locked( &f.target, &identity(), "gitofish installer: v2" ).expect( "sync locked" );
	let commit  = outcome.committed().expect( "a commit" );
	let repo    = f.target.open().expect( "open" );
	let c       = repo.find_commit( commit ).expect( "commit" );

	assert_eq!( c.message().ok()               , Some("gitofish installer: v2") );
	assert_eq!( c.parent_id(0).expect("parent"), c1                             );
	assert_eq!( f.bare_deploy()                , Some(commit)                   );
	assert_eq!( fs::read_to_string(&f.target.lock).expect("lock"), "" );
}



/// It waits for an operation that holds the lock.
//
#[ test ]
//
fn sync_locked_waits_for_the_lock()
{
	let f = Fixture::new();
	first_push( &f, &[("index.html", "v1")] );
	f.write( "index.html", "installer" );

	let mut child = Command::new( "sleep" ).arg( "60" ).spawn().expect( "spawn sleep" );
	let holder    = Holder::of_transaction( &child.id().to_string() ).expect( "holder" );

	lock::acquire( &f.target.lock, holder, LIMIT, |_| {} ).expect( "acquire" );

	let target = f.target.clone();
	let waiter = thread::spawn( move || sync_locked( &target, &identity(), "gitofish installer: v2" ) );

	thread::sleep( lock::POLL * 5 );
	assert!( !waiter.is_finished(), "sync_locked didn't wait for the lock" );

	lock::release( &f.target.lock, holder ).expect( "release" );

	let outcome = waiter.join().expect( "join" ).expect( "sync locked" );
	assert!( outcome.committed().is_some() );

	let _ = child.kill();
	let _ = child.wait();
}
