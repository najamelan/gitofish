//! Adopting a tree that exists, owned by root (spec §7.6): the generated `.gitofish.yml`, a git dir
//! taken over with its history, the refusals.
//!
//! As in tests/root_tree.rs, "root" is the current user and group. Adopting sets the umask of the
//! process to 0077: these tests have a binary of their own.
//
mod common;

use
{
	common            :: { identity, Fixture                                       } ,
	git2              :: Repository                                                  ,
	libgitofish       :: { adopt, permissions::{ Rules, TreeOwner }                } ,
	nix::unistd       :: { getgid, getuid                                          } ,
	pretty_assertions :: assert_eq                                                   ,
	std               :: { collections::BTreeMap, fs, os::unix::fs::PermissionsExt } ,
};


fn root_fixture() -> Fixture
{
	let mut f = Fixture::new();

	f.target.owner = TreeOwner::Root
	{
		uid: getuid().as_raw() ,
		gid: getgid().as_raw() ,
	};

	fs::create_dir( &f.target.tree ).expect( "the tree" );
	f
}


fn chmod( f: &Fixture, path: &str, mode: u32 )
{
	fs::set_permissions( f.path(path), fs::Permissions::from_mode(mode) ).expect( "chmod" );
}



/// A small `/etc`: the usual modes, and some that differ.
//
fn populate( f: &Fixture )
{
	for (path, mode) in [
		( "hostname"         , 0o644 ) ,
		( "shadow"           , 0o640 ) ,
		( "sudoers"          , 0o440 ) ,
		( "cron.daily/backup", 0o755 ) ,
		( "ssl/private/key"  , 0o600 ) ,
	]
	{
		f.write( path, &format!("# {path}\n") );
		chmod( f, path, mode );
	}


	chmod( f, "cron.daily" , 0o755 );
	chmod( f, "ssl"        , 0o755 );
	chmod( f, "ssl/private", 0o710 );
}



/// Every file and directory of the tree but the gitfile, with its mode.
//
fn modes( f: &Fixture ) -> BTreeMap<String, u32>
{
	let mut out = BTreeMap::new();


	for entry in walkdir( &f.target.tree )
	{
		let rel = entry.strip_prefix( &f.target.tree ).expect( "in the tree" ).to_string_lossy().into_owned();

		if rel.is_empty() || rel == ".git" { continue }

		out.insert( rel, fs::symlink_metadata( &entry ).expect( "stat" ).permissions().mode() & 0o7777 );
	}


	out
}



fn walkdir( dir: &std::path::Path ) -> Vec<std::path::PathBuf>
{
	let mut out = vec![dir.to_path_buf()];


	for entry in fs::read_dir(dir).expect( "read_dir" )
	{
		let path = entry.expect( "entry" ).path();

		if path.is_dir() && !path.is_symlink()
		{
			out.extend( walkdir(&path) )
		}

		else { out.push( path ) }
	}


	out
}



/// The adoption commit holds everything, and its `.gitofish.yml` gives every path exactly the mode it
/// has: applying it changes nothing, and a sync after it finds nothing to commit.
//
#[ test ]
//
fn generated_rules_reproduce_the_tree()
{
	let f = root_fixture();

	populate( &f );

	let before  = modes( &f );
	let outcome = adopt( &f.target, &identity() ).expect( "adopt" );
	let commit  = outcome.committed().expect( "the adoption commit" );

	assert_eq!( f.bare_deploy(), Some(commit), "pushed" );

	let files = f.files_of( &f.bare, commit );
	let names: Vec<&str> = files.iter().map( |(p, _)| p.as_str() ).collect();

	assert_eq!
	(
		names,
		[
			".gitofish.yml",
			"cron.daily/backup",
			"hostname",
			"shadow",
			"ssl/private/key",
			"sudoers"
		],
	);

	let yml = &files[0].1;


	for rule in [
		"\"cron.daily\": 0755",
		"\"cron.daily/backup\": 0755",
		"\"hostname\": 0644",
		"\"shadow\": 0640",
		"\"ssl\": 0755",
		"\"ssl/private\": 0710",
		"\"sudoers\": 0440",
	]
	{
		assert!( yml.contains(rule), "{rule} in:\n{yml}" );
	}


	assert!
	(
		   !yml.contains( "\"**\"" )
		&& !yml.contains( "\"ssl/private/key\"" ),
		"no pattern, and no rule where the defaults fit:\n{yml}",
	);

	assert_eq!( f.bare.find_commit(commit).expect("commit").message().ok(), Some(libgitofish::adopt::MESSAGE) );

	// Applying the rules, as a deploy does, changes nothing.
	//
	let repo    = Repository::open( &f.target.git_dir ).expect( "open" );
	let tracked = libgitofish::permissions::tracked( &repo, commit ).expect( "tracked" );


	Rules::of_commit( &repo, commit )

		.expect( "rules" )
		.apply( &f.target.tree, f.target.owner, &tracked, None )
		.expect( "apply" );


	let mut after = modes( &f );
	after.remove( ".gitofish.yml" );

	assert_eq!( after                  , before                               );
	assert_eq!( f.mode(".gitofish.yml"), 0o600                                );
	assert_eq!( f.mode(".git"         ), 0o600 , "the gitfile is root's only" );

	assert!( libgitofish::sync(&f.target, &identity()).expect("sync").committed().is_none() );
}



/// A git dir moved out of the tree (etckeeper, plain git): its history and the commit's parent are
/// kept, `master` becomes the deploy branch, and its configuration is set aside.
//
#[ test ]
//
fn existing_history_kept()
{
	let f = root_fixture();

	populate( &f );

	let old = Repository::init( &f.target.tree ).expect( "git init in the tree" );

	old.config().expect( "config" ).set_str( "user.name", "etckeeper" ).expect( "user.name" );

	// etckeeper tracks everything: private keys, with modes "**" doesn't give them, and a folder that
	// holds nothing else.
	//
	f.write( "ssh/ssh_host_ed25519_key", "private" );
	chmod( &f, "ssh/ssh_host_ed25519_key", 0o600 );
	chmod( &f, "ssh"                     , 0o755 );

	let mut index = old.index().expect( "index" );
	index.add_path( std::path::Path::new("hostname"                ) ).expect( "add" );
	index.add_path( std::path::Path::new("ssh/ssh_host_ed25519_key") ).expect( "add" );
	index.add_path( std::path::Path::new("ssl/private/key"         ) ).expect( "add" );
	index.write().expect( "write index" );

	let tree      = old.find_tree( index.write_tree().expect("tree") ).expect( "tree" );
	let signature = git2::Signature::now( "etckeeper", "root@test" ).expect( "sig" );


	let first =

		old.commit
		(
			Some("refs/heads/master") ,
			&signature                ,
			&signature                ,
			"daily autocommit"        ,
			&tree                     ,
			&[]                       ,

		).expect( "commit" );


	drop( tree );
	drop( old  );
	fs::rename( f.path(".git"), &f.target.git_dir ).expect( "move the git dir, as the installer does" );

	// The installer's block for private keys.
	//
	f.write( ".gitignore", "ssh/ssh_host_*_key\nssl/private/\n" );
	fs::set_permissions( f.path(".gitignore"), fs::Permissions::from_mode(0o644) ).expect( "chmod" );

	let commit = adopt( &f.target, &identity() ).expect( "adopt" ).committed().expect( "the adoption commit" );

	assert_eq!( f.bare.find_commit(commit).expect("commit").parent_id(0).expect("parent"), first );

	let repo = Repository::open( &f.target.git_dir ).expect( "open" );

	assert!( repo.find_reference("refs/heads/master").is_err(), "master renamed" );
	assert_eq!( repo.head().expect("head").name().ok(), Some("refs/heads/deploy") );
	assert!( f.target.git_dir.join("config.before-gitofish").exists() );

	let files: Vec<String> = f.files_of( &f.bare, commit ).into_iter().map( |(p, _)| p ).collect();

	assert!( !files.iter().any(|p| p.starts_with( "ssh/" )), "the private key is untracked: {files:?}" );
	assert!( !files.iter().any(|p| p.starts_with( "ssl/" )), "so is ssl/private/: {files:?}" );
	assert!( f.path("ssh/ssh_host_ed25519_key").exists(), "and stays in the tree" );

	// No rule for what isn't tracked any more: a deploy on top of the adoption works (it fails on a
	// literal rule for a path that isn't tracked).
	//
	let yml = f.files_of( &f.bare, commit ).into_iter().find( |(p, _)| p == ".gitofish.yml" ).expect( "yml" ).1;

	assert!( !yml.contains( "ssh_host" ) && !yml.contains( "ssl" ), "{yml}" );

	let mut next: Vec<(String, String)> = f.files_of( &f.bare, commit );

	next.iter_mut().filter( |(p, _)| p == "hostname" ).for_each( |(_, c)| *c = "renamed".into() );

	let next: Vec<(&str, &str)> = next.iter().map( |(p, c)| ( p.as_str(), c.as_str() ) ).collect();
	let w2 = f.dev_commit( &[commit], &next );

	libgitofish::deploy( &f.target, &identity(), commit, w2 ).expect( "a deploy after the adoption" );
	assert_eq!( fs::read_to_string(f.path("hostname")).expect("read"), "renamed" );
}



/// An adoption that stops after the git dir was taken over (here: the push fails) and runs again
/// (spec §6.7 E41, E43): the configuration set aside the first time stays, and the second run pushes the
/// commit the first made, without a second one.
//
#[ test ]
//
fn adoption_run_again()
{
	let mut f = root_fixture();

	populate( &f );

	let old = Repository::init( &f.target.tree ).expect( "git init in the tree" );

	old.config().expect( "config" ).set_str( "user.name", "etckeeper" ).expect( "user.name" );

	let mut index = old.index().expect( "index" );
	index.add_path( std::path::Path::new("hostname") ).expect( "add" );
	index.write().expect( "write index" );

	let tree      = old.find_tree( index.write_tree().expect("tree") ).expect( "tree" );
	let signature = git2::Signature::now( "etckeeper", "root@test" ).expect( "sig" );


	let first =

		old.commit
		(
			Some("refs/heads/master") ,
			&signature                ,
			&signature                ,
			"daily autocommit"        ,
			&tree                     ,
			&[]                       ,

		).expect( "commit" );


	drop( tree );
	drop( old  );
	fs::rename( f.path(".git"), &f.target.git_dir ).expect( "move the git dir, as the installer does" );

	let url = f.target.remote_url.clone();

	f.target.remote_url = libgitofish::transport::url( "nosuchrepo" );

	adopt( &f.target, &identity() ).expect_err( "the push fails" );
	assert_eq!( f.bare_deploy(), None );

	f.target.remote_url = url;

	let commit = adopt( &f.target, &identity() ).expect( "adopt again" ).root().map( |r| r.committed );

	assert_eq!( commit, Some(None), "no second adoption commit" );

	let pushed = f.bare_deploy().expect( "pushed" );
	let parent = f.bare.find_commit( pushed ).expect( "commit" ).parent_id(0).expect( "parent" );

	assert_eq!( parent, first, "the adoption commit of the first run, on the kept history" );

	let aside = fs::read_to_string( f.target.git_dir.join("config.before-gitofish") ).expect( "set aside" );

	assert!( aside.contains("etckeeper"), "the configuration from before gitofish: {aside}" );
}



/// `/etc/.git` still a directory: the installer must move it first.
//
#[ test ]
//
fn git_dir_in_tree_refused()
{
	let f = root_fixture();

	populate( &f );
	Repository::init( &f.target.tree ).expect( "git init in the tree" );

	let e = format!( "{:#}", adopt(&f.target, &identity()).expect_err("refused") );

	assert!( e.contains("move it to"), "{e}" );
}


/// A mode no rule can express stops the adoption before anything is committed or pushed.
//
#[ test ]
//
fn inexpressible_mode_refused()
{
	let f = root_fixture();

	populate( &f );
	chmod( &f, "hostname", 0o666 );

	let e = format!( "{:#}", adopt(&f.target, &identity()).expect_err("refused") );

	assert!( e.contains("hostname (0666)"), "{e}" );
	assert_eq!( f.bare_deploy(), None );
	assert!( !f.path(".gitofish.yml").exists() );
}


/// An existing `.gitofish.yml` is kept, and must describe the tree.
//
#[ test ]
//
fn existing_rules_checked()
{
	let f = root_fixture();

	populate( &f );
	f.write( ".gitofish.yml", "permissions:\n  \"**\": 0644\n" );
	chmod( &f, ".gitofish.yml", 0o644 );

	let e = format!( "{:#}", adopt(&f.target, &identity()).expect_err("refused") );

	assert!( e.contains("doesn't describe"), "{e}" );
}
