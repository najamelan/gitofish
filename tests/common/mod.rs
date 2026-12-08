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

		let dir     = parent.join( format!( "gitofish-test-{}", std::process::id() ) );
		let wrapper = dir.join( "remote" );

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


		if !Path::new( &format!( "/proc/{pid}" ) ).exists()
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


/// A bare repo, a target, and the developer's view of the bare repo.
//
pub struct Fixture
{
	/// Removed on drop.
	//
	pub dir: TempDir,

	/// The developer's gitolite repo.
	//
	pub bare: Repository,

	/// The managed repo.
	//
	pub target: Target,
}


impl Drop for Fixture
{
	fn drop( &mut self )
	{
		let _ = fs::remove_file( served().join( format!( "{}.git", self.target.name ) ) );
	}
}



impl Fixture
{
	/// A fresh bare repo with HEAD on `deploy` and `allowAnySHA1InWant` (as the installer sets them),
	/// and a target without tree. Each fixture gets its own repo name, as they share the transport.
	//
	pub fn new() -> Self
	{
		static COUNT: AtomicUsize = AtomicUsize::new(0);

		let served = served();
		let name   = format!( "website-{}", COUNT.fetch_add( 1, Ordering::Relaxed ) );
		let dir    = tempfile::Builder::new().prefix( "gitofish-fixture-" ).tempdir_in( ram_or_tmp() ).expect( "temp dir" );
		let bare   = Repository::init_bare( dir.path().join("bare.git") ).expect( "init bare" );

		bare.set_head( "refs/heads/deploy" ).expect( "HEAD → deploy" );
		bare.config().expect( "config" ).set_bool( "uploadpack.allowAnySHA1InWant", true ).expect( "allowAnySHA1InWant" );

		std::os::unix::fs::symlink( bare.path(), served.join( format!( "{name}.git" ) ) ).expect( "serve bare" );

		fs::create_dir( dir.path().join("git") ).expect( "parent of the git dirs" );

		let target = Target
		{
			tree          : dir.path().join( "tree" )                       ,
			git_dir       : dir.path().join( format!( "git/{name}.git" ) )  ,
			branch        : "deploy".into()                                 ,
			runtime_group : Some( own_group() )                             ,
			remove_dot_git: false                                           ,
			remote_url    : transport::url( &name )                         ,
			lock          : dir.path().join( format!( "git/{name}.lock" ) ) ,
			name                                                            ,
		};

		Self { dir, bare, target }
	}



	/// A developer commit in the bare repo's object store, not on any branch: what the deploy hook
	/// sees during a push. `files` replaces the whole tree; `None` contents delete nothing, there is
	/// simply no such file.
	//
	pub fn dev_commit( &self, parents: &[Oid], files: &[(&str, &str)] ) -> Oid
	{
		let mut index = git2::Index::new().expect( "index" );


		for (path, contents) in files
		{
			let blob = self.bare.blob( contents.as_bytes() ).expect( "blob" );

			let entry = git2::IndexEntry
			{
				ctime         : git2::IndexTime::new( 0, 0 ) ,
				mtime         : git2::IndexTime::new( 0, 0 ) ,
				dev           : 0                            ,
				ino           : 0                            ,
				mode          : 0o100644                     ,
				uid           : 0                            ,
				gid           : 0                            ,
				file_size     : contents.len() as u32        ,
				id            : blob                         ,
				flags         : 0                            ,
				flags_extended: 0                            ,
				path          : path.as_bytes().to_vec()     ,
			};

			index.add( &entry ).expect( "add to index" );
		}


		let tree      = self.bare.find_tree( index.write_tree_to( &self.bare ).expect("tree") ).expect( "find tree" );
		let signature = Signature::now( "dev", "dev@test" ).expect( "signature" );

		let parents = parents.iter().map( |p| self.bare.find_commit( *p ).expect( "parent" ) ).collect::<Vec<_>>();
		let parents = parents.iter().collect::<Vec<_>>();

		self.bare.commit( None, &signature, &signature, "dev commit", &tree, &parents ).expect( "commit" )
	}



	/// The end of a successful push: the bare repo's deploy branch moves.
	//
	pub fn move_bare( &self, to: Oid )
	{
		self.bare.reference( "refs/heads/deploy", to, true, "test: push" ).expect( "move bare deploy" );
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
	//
	pub fn write( &self, file: &str, contents: &str )
	{
		let path = self.path( file );

		fs::create_dir_all( path.parent().expect("parent") ).expect( "mkdir" );
		fs::write( path, contents ).expect( "write" );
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
//
fn own_group() -> String
{
	let gid = nix::unistd::getgid();

	nix::unistd::Group::from_gid(gid).expect( "getgrgid" ).expect( "own group" ).name
}
