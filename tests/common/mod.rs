//! Test fixture: a bare repo standing in for gitolite's, and a target deployed from it.
//!
//! Runs without gitolite, sudo or other users (spec §4.1 L2). The tree reaches the bare repo through
//! gitofish's real transport, but the remote wrapper is a stand-in ([`WRAPPER`]) that runs
//! `git-upload-pack` or `git-receive-pack` directly instead of gitolite-shell: the deploy depends on
//! fetching a commit no ref points to yet, which only the smart protocol does (libgit2's transport for
//! plain paths can't). The VM tests cover the rest: gitolite, the hooks, permissions across users.
//!
//! A developer's push is simulated the way the `reference-transaction` hook sees it: the commit is in
//! the bare repo's object store, `deploy` runs, and only then does the bare repo's branch move.
//
#![ allow( dead_code ) ]

use
{
	git2        :: { Oid, Repository, Signature                } ,
	libgitofish :: { transport, Identity, Target               } ,
	std         :: { fs, os::unix::fs::PermissionsExt, path::* } ,
	tempfile    :: TempDir                                       ,

	std::sync :: { atomic::{ AtomicUsize, Ordering }, OnceLock } ,
};


/// Stand-in for the remote wrapper (installer/files/remote): run the git command on the repos in its
/// own directory, without the user's git configuration.
//
const WRAPPER: &str = "#!/usr/bin/fish --no-config
cd ( status dirname )
set --export GIT_CONFIG_GLOBAL   /dev/null
set --export GIT_CONFIG_NOSYSTEM 1
eval exec $argv[-1]
";



/// The directory the transport serves repos from, shared by all tests of a process: the transport is
/// registered once per process. It holds the wrapper and a symlink to each test's bare repo.
//
fn served() -> &'static Path
{
	static SERVED: OnceLock<PathBuf> = OnceLock::new();

	SERVED.get_or_init( ||
	{
		let parent = ram_or_tmp();

		remove_stale( &parent );

		let dir     = parent.join( format!("gitofish-test-{}", std::process::id()) );
		let wrapper = dir   .join( "remote"                                        );

		fs::create_dir_all( &dir ).expect( "served dir" );
		fs::write( &wrapper, WRAPPER ).expect( "wrapper" );
		fs::set_permissions( &wrapper, fs::Permissions::from_mode(0o700) ).expect( "chmod wrapper" );

		libgitofish::isolate_from_git_config().expect( "isolate from git config" );
		transport::register( wrapper ).expect( "register transport" );

		dir
	})
}



/// Served dirs of test processes that are gone: tests can't clean up after the last one.
//
fn remove_stale( parent: &Path )
{
	let Ok( entries ) = fs::read_dir( parent )

	else
	{
		return;
	};


	for entry in entries.flatten()
	{
		let name = entry.file_name().to_string_lossy().into_owned();


		let Some(pid) = name.strip_prefix( "gitofish-test-" ).and_then( |p| p.parse::<u32>().ok() )

		else
		{
			continue;
		};


		if !Path::new( &format!("/proc/{pid}") ).exists()
		{
			let _ = fs::remove_dir_all( entry.path() );
		}
	}
}



/// In RAM when possible: the tests write many small files.
//
fn ram_or_tmp() -> PathBuf
{
	let ram = Path::new( "/dev/shm" );

	match ram.is_dir()
	{
		true  => ram.to_path_buf()    ,
		false => std::env::temp_dir() ,
	}
}


/// The identity of server commits in the tests.
//
pub fn identity() -> Identity
{
	Identity
	{
		name : "content"      .into() ,
		email: "content@test" .into() ,
	}
}


/// A bare repo served by the test transport, like a gitolite repo. Stops being served on drop.
//
pub struct Served
{
	/// Its name in `gitofish://gitolite/<name>` URLs.
	//
	pub name: String,

	/// The repo.
	//
	pub repo: Repository,
}



impl Served
{
	/// A fresh bare repo in `dir`, with HEAD on `deploy` and `allowAnySHA1InWant` (as the installer
	/// sets them). Its name is `<base>-<n>`: unique, as all tests of a process share the transport.
	//
	pub fn new( base: &str, dir: &Path ) -> Self
	{
		static COUNT: AtomicUsize = AtomicUsize::new(0);

		let name = format!( "{base}-{}", COUNT.fetch_add(1, Ordering::Relaxed) );
		let repo = Repository::init_bare( dir.join(format!("{name}.git")) ).expect( "init bare" );

		repo.set_head( "refs/heads/deploy" ).expect( "HEAD → deploy" );
		repo.config().expect( "config" ).set_bool( "uploadpack.allowAnySHA1InWant", true ).expect( "allowAnySHA1InWant" );

		std::os::unix::fs::symlink( repo.path(), served().join(format!("{name}.git")) ).expect( "serve bare" );

		Self { name, repo }
	}


	/// A developer commit in this repo's object store, not on any branch: what the deploy hook sees
	/// during a push. See [`commit_in`].
	//
	pub fn commit( &self, parents: &[Oid], files: &[(&str, &str)], submodules: &[(&str, Oid)] ) -> Oid
	{
		commit_in( &self.repo, parents, files, submodules )
	}


	/// Move the deploy branch, as a developer's push does.
	//
	pub fn move_deploy( &self, to: Oid )
	{
		self.repo.reference( "refs/heads/deploy", to, true, "test: push" ).expect( "move deploy" );
	}


	/// The deploy branch.
	//
	pub fn deploy( &self ) -> Option<Oid>
	{
		self.repo.refname_to_id( "refs/heads/deploy" ).ok()
	}
}



impl Drop for Served
{
	fn drop( &mut self )
	{
		let _ = fs::remove_file( served().join(format!("{}.git", self.name)) );
	}
}



/// A commit in `repo`'s object store, on no branch. `files` and `submodules` (path and commit) make up
/// the whole tree. A file whose contents start with `#!` is committed as executable (mode 100755).
//
pub fn commit_in( repo: &Repository, parents: &[Oid], files: &[(&str, &str)], submodules: &[(&str, Oid)] ) -> Oid
{
	let mut index = git2::Index::new().expect( "index" );

	let entry = |path: &str, mode: u32, id: Oid, size: usize| git2::IndexEntry
	{
		ctime         : git2::IndexTime::new( 0, 0 ) ,
		mtime         : git2::IndexTime::new( 0, 0 ) ,
		dev           : 0                            ,
		ino           : 0                            ,
		mode                                         ,
		uid           : 0                            ,
		gid           : 0                            ,
		file_size     : size as u32                  ,
		id                                           ,
		flags         : 0                            ,
		flags_extended: 0                            ,
		path          : path.as_bytes().to_vec()     ,
	};


	for (path, contents) in files
	{
		let blob = repo.blob( contents.as_bytes() ).expect( "blob" );


		let mode = if contents.starts_with( "#!" ) { 0o100755 }

		else { 0o100644 };


		index.add( &entry(path, mode, blob, contents.len()) ).expect( "add file" );
	}


	// A submodule is a gitlink: an entry of mode 160000 that names a commit of another repo.
	//
	for (path, commit) in submodules
	{
		index.add( &entry(path, 0o160000, *commit, 0) ).expect( "add gitlink" );
	}


	let tree      = repo.find_tree( index.write_tree_to(repo).expect("tree") ).expect( "find tree" );
	let signature = Signature::now( "dev", "dev@test" ).expect( "signature" );

	let parents = parents.iter().map( |p| repo.find_commit( *p ).expect( "parent" ) ).collect::<Vec<_>>();
	let parents = parents.iter().collect::<Vec<_>>();

	repo.commit( None, &signature, &signature, "dev commit", &tree, &parents ).expect( "commit" )
}



/// The contents of a `.gitmodules` for submodules given as (path, repo name): relative URLs, as
/// gitofish requires (`../<repo>`), name = path.
//
pub fn gitmodules( submodules: &[(&str, &str)] ) -> String
{
	submodules

		.iter()
		.map( |(path, repo)| format!( "[submodule \"{path}\"]\n\tpath = {path}\n\turl = ../{repo}\n" ) )
		.collect()
}



/// A bare repo, a target, and the developer's view of the bare repo.
//
pub struct Fixture
{
	/// The developer's gitolite repo. Before `dir`: dropped first.
	//
	pub served: Served,

	/// The developer's gitolite repo (= `served.repo`).
	//
	pub bare: Repository,

	/// The managed repo.
	//
	pub target: Target,

	/// Removed on drop.
	//
	pub dir: TempDir,
}



impl Fixture
{
	/// A fresh bare repo and a target without tree.
	//
	pub fn new() -> Self
	{
		let dir    = tempfile::Builder::new().prefix( "gitofish-fixture-" ).tempdir_in( ram_or_tmp() ).expect( "temp dir" );
		let served = Served::new( "website", dir.path() );
		let bare   = Repository::open_bare( served.repo.path() ).expect( "open bare" );
		let name   = served.name.clone();

		fs::create_dir( dir.path().join("git") ).expect( "parent of the git dirs" );

		let target = Target
		{
			tree          : dir.path().join( "tree" )                     ,
			git_dir       : dir.path().join( format!("git/{name}.git") )  ,
			branch        : "deploy".into()                               ,
			runtime_group : Some( own_group() )                           ,
			remove_dot_git: false                                         ,
			remote_url    : transport::url( &name )                       ,
			lock          : dir.path().join( format!("git/{name}.lock") ) ,
			lock_timeout  : std::time::Duration::from_secs(600)           ,
			claims        : dir.path().join( "git/claims" )               ,
			owner         : libgitofish::permissions::TreeOwner::Content  ,
			name                                                          ,
		};

		Self { served, bare, target, dir }
	}



	/// Another served repo, e.g. for a submodule.
	//
	pub fn add_repo( &self, base: &str ) -> Served
	{
		Served::new( base, self.dir.path() )
	}


	/// A developer commit in the bare repo, on no branch: see [`commit_in`].
	//
	pub fn dev_commit( &self, parents: &[Oid], files: &[(&str, &str)] ) -> Oid
	{
		commit_in( &self.bare, parents, files, &[] )
	}


	/// A developer commit in the bare repo with submodules: see [`commit_in`].
	//
	pub fn dev_commit_with( &self, parents: &[Oid], files: &[(&str, &str)], submodules: &[(&str, Oid)] ) -> Oid
	{
		commit_in( &self.bare, parents, files, submodules )
	}


	/// The end of a successful push: the bare repo's deploy branch moves.
	//
	pub fn move_bare( &self, to: Oid )
	{
		self.bare.reference( "refs/heads/deploy", to, true, "test: push" ).expect( "move bare deploy" );

		// What git runs next: the hook's `committed` state.
		//
		libgitofish::deploy::committed( &self.target, to ).expect( "committed" );
	}


	/// The bare repo's deploy branch.
	//
	pub fn bare_deploy( &self ) -> Option<Oid>
	{
		self.bare.refname_to_id( "refs/heads/deploy" ).ok()
	}


	/// The tree's deploy branch.
	//
	pub fn tree_deploy( &self ) -> Oid
	{
		self.target.open().expect( "open tree" ).refname_to_id( "refs/heads/deploy" ).expect( "tree deploy" )
	}


	/// A file of the tree.
	//
	pub fn path( &self, file: &str ) -> PathBuf
	{
		self.target.tree.join( file )
	}


	/// Contents of a file of the tree, `None` when it doesn't exist.
	//
	pub fn read( &self, file: &str ) -> Option<String>
	{
		fs::read_to_string( self.path(file) ).ok()
	}



	/// Write a file in the tree, as the runtime user (or an attacker) would.
	/// In a content tree, what the file owner would create with gitofish's umask (`0027`, set in
	/// `main`): new files `0640`, new directories `2750`, the defaults of FIX-PERMISSIONS. Otherwise a
	/// SYNC would record the test process's own umask as modes changed on the server.
	//
	pub fn write( &self, file: &str, contents: &str )
	{
		let path    = self.path( file );
		let content = matches!( self.target.owner, libgitofish::permissions::TreeOwner::Content );
		let new     = !path.exists();


		let missing: Vec<PathBuf> =

			path.ancestors().skip(1).take_while( |d| !d.exists() ).map( Path::to_path_buf ).collect();


		fs::create_dir_all( path.parent().expect("parent") ).expect( "mkdir" );
		fs::write( &path, contents ).expect( "write" );

		if content
		{
			for dir in missing
			{
				fs::set_permissions( dir, fs::Permissions::from_mode(0o2750) ).expect( "chmod dir" );
			}


			if new
			{
				fs::set_permissions( &path, fs::Permissions::from_mode(0o640) ).expect( "chmod file" );
			}
		}
	}



	/// Mode of a file or directory, permission bits and setgid.
	//
	pub fn mode( &self, file: &str ) -> u32
	{
		fs::metadata( self.path(file) ).expect( "metadata" ).permissions().mode() & 0o7777
	}



	/// A commit's files and their contents, sorted.
	//
	pub fn files_of( &self, repo: &Repository, commit: Oid ) -> Vec<(String, String)>
	{
		let tree      = repo.find_commit( commit ).expect( "commit" ).tree().expect( "tree" );
		let mut files = Vec::new();


		tree

			.walk( git2::TreeWalkMode::PreOrder, |dir, entry|
			{
				if let Ok( blob ) = entry.to_object( repo ).and_then( |o| o.peel_to_blob() )
				{
					let name = format!( "{dir}{}", entry.name().expect("utf8 name") );
					files.push( ( name, String::from_utf8_lossy( blob.content() ).into_owned() ) );
				}


				git2::TreeWalkResult::Ok
			})
			.expect( "walk" );


		files.sort();
		files
	}
}



/// The primary group of the user running the tests: a runtime group the tests may give the tree to.
/// An empty folder the file owner can't write to, made on the server: git doesn't see it, and a checkout
/// that writes into it fails. The restore may remove it again.
//
pub fn locked_dir( f: &Fixture, path: &str ) -> PathBuf
{
	let dir = f.path( path );

	fs::create_dir( &dir ).expect( "mkdir" );
	fs::set_permissions( &dir, fs::Permissions::from_mode(0o550) ).expect( "chmod" );

	dir
}


/// Make a [`locked_dir`] writable again, if the restore left it.
//
pub fn unlock( dir: &Path )
{
	let _ = fs::set_permissions( dir, fs::Permissions::from_mode(0o750) );
}


pub fn own_group() -> String
{
	let gid = nix::unistd::getgid();

	nix::unistd::Group::from_gid(gid).expect( "getgrgid" ).expect( "own group" ).name
}
