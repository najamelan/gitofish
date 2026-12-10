//! Adopting a tree that exists already, owned by root: `/etc` (spec §7.6). The server's state becomes
//! the first commit developers clone.
//!
//! The installer does what needs the system around it, before: removing etckeeper, moving an existing
//! `/etc/.git` directory to the git dir (`mv`, which also crosses file systems), writing `.gitignore`.
//! This does the rest, under the repo lock.
//
use
{
	crate :: { import::*, claim, lock::{ self, Holder }                                 } ,
	crate :: { permissions::{ self, TreeOwner }, record, sync, Identity, Target, REMOTE } ,
};



use std::os::unix::fs::PermissionsExt;


/// The message of the adoption commit.
//
pub const MESSAGE: &str = "gitofish: adopted the server's files";


/// Adopt the tree of `target`: set up its git dir (an existing one keeps its history), generate and check
/// `.gitofish.yml`, commit everything and push it to the bare repo.
//
pub fn adopt( target: &Target, identity: &Identity ) -> Result<sync::SyncOutcome>
{
	let TreeOwner::Root { uid, gid } = target.owner

	else
	{
		bail!( "only a tree that belongs to root can be adopted: run as root" );
	};


	if target.tree.join( ".git" ).is_dir()
	{
		bail!
		(
			"{} is a directory: move it to {} first, the git dir is kept outside the tree" ,
			target.tree.join(".git").display()                                             ,
			target.git_dir.display()                                                       ,
		);
	}


	// What gitofish creates in the git dir is root's only.
	//
	nix::sys::stat::umask( nix::sys::stat::Mode::from_bits_truncate(0o077) );

	let holder = Holder::of_transaction( &std::process::id().to_string() )?;

	record::lock_and_recover( target, holder )?;

	let adopted  = adopt_locked( target, identity, uid, gid );
	let released = lock::release( &target.lock, holder );

	let outcome = adopted?;
	released?;

	Ok( outcome )
}



fn adopt_locked( target: &Target, identity: &Identity, uid: u32, gid: u32 ) -> Result<sync::SyncOutcome>
{
	claim::claim( &target.claims, &target.name, &target.name )?;

	let repo = match target.git_dir.exists()
	{
		true  => take_over( target )? ,
		false => init( target )?      ,
	};

	// The gitfile: the tree's link to its git dir. Root's only, like the git dir.
	//
	repo.set_workdir( &target.tree, true )?;
	fs::set_permissions( target.tree.join(".git"), fs::Permissions::from_mode(0o600) )?;

	configure( &repo, target )?;
	drop( repo );

	let repo = target.open()?;

	untrack_ignored( &repo )?;
	permissions::adopt_rules( &repo, &target.tree, uid, gid )?;

	info!( "{}: adopting {}", target.name, target.tree.display() );

	sync::sync_first( target, identity, MESSAGE )
}



/// A new git dir, with the deploy branch unborn.
//
fn init( target: &Target ) -> Result<Repository>
{
	let mut options = RepositoryInitOptions::new();


	options

		.workdir_path ( &target.tree   )
		.initial_head ( &target.branch )
		.no_reinit    (  true          )
		.no_dotgit_dir(  true          )
		.mkpath       ( false          );


	Repository::init_opts( &target.git_dir, &options )

		.with_context( || format!( "creating the git dir {}", target.git_dir.display() ) )
}



/// An existing git dir, moved here by the installer: its history is kept. Its configuration is set
/// aside (`config.before-gitofish`), because gitofish accepts only the keys it writes (spec §6.2), and
/// its current branch becomes the deploy branch (etckeeper uses `master`).
///
/// Or the git dir of an adoption that stopped, run again (spec §6.7 E41): its configuration is
/// gitofish's already, and the one set aside the first time stays.
//
fn take_over( target: &Target ) -> Result<Repository>
{
	let config = target.git_dir.join( "config"                 );
	let aside  = target.git_dir.join( "config.before-gitofish" );
	let before = Repository::open_bare( &target.git_dir )?.config()?.open_level( ConfigLevel::Local )?;


	if before.get_i32( "core.repositoryformatversion" ).unwrap_or(0) != 0
	{
		bail!( "{}: repository format version 1 (extensions, sha256) is not supported", target.git_dir.display() );
	}


	let ours = before.get_string( &format!("remote.{REMOTE}.url") ).is_ok_and( |url| url == target.remote_url );

	drop( before );


	if ours || aside.exists()
	{
		info!( "{}: an adoption run again, its configuration is gitofish's already", target.git_dir.display() );
	}

	else
	{
		fs::rename( &config, &aside )?;

		let mut fresh = git2::Config::open( &config )?;

		fresh.set_i32( "core.repositoryformatversion", 0 )?;
		fresh.set_bool( "core.filemode", true )?;
		fresh.set_bool( "core.bare", false )?;
		fresh.set_bool( "core.logallrefupdates", true )?;
	}


	let repo = Repository::open( &target.git_dir )?;
	let head = repo.find_reference( "HEAD" )?.symbolic_target().ok().flatten().map( String::from );
	let want = target.branch_ref();


	match head
	{
		Some( ref head ) if *head == want => {}

		// A branch with commits: renamed. One without (a git dir never committed to): HEAD moves.
		//
		Some( head ) =>
		{
			if repo.find_reference( &want ).is_ok()
			{
				bail!( "{}: HEAD is on {head}, and {want} exists too: which one to keep?", target.git_dir.display() );
			}


			if let Ok( reference ) = repo.find_reference( &head )
			{
				repo.reference
				(
					&want                                                              ,
					reference.target().ok_or_else(|| anyhow!( "{head} is symbolic" ))? ,
					false                                                              ,
					"gitofish: adopted"                                                ,
				)?;

				repo.find_reference( &head )?.delete()?;

				info!( "{}: branch {head} renamed to {want}", target.git_dir.display() );
			}


			repo.set_head( &want )?;
		}

		None => bail!( "{}: HEAD is detached: check out a branch first", target.git_dir.display() )
	}


	drop( repo );

	Repository::open( &target.git_dir ).map_err( Into::into )
}



/// The remote and the deploy branch's upstream, as for a deployed tree. Other remotes go: gitolite is
/// the only one.
//
fn configure( repo: &Repository, target: &Target ) -> Result<()>
{
	for name in repo.remotes()?.iter().flatten().flatten().map( String::from ).collect::<Vec<_>>()
	{
		repo.remote_delete( &name )?;
	}


	repo.remote( REMOTE, &target.remote_url )?;

	let mut config = repo.config()?;

	config.set_str( &format!("branch.{}.remote", target.branch),  REMOTE              )?;
	config.set_str( &format!("branch.{}.merge" , target.branch), &target.branch_ref() )?;

	Ok(())
}



/// Files the history tracks that `.gitignore` now ignores (an etckeeper history tracks everything, the
/// server's private keys included) leave the index: the adoption commit deletes them from the repo,
/// not from the tree. Commits before it still hold them.
//
fn untrack_ignored( repo: &Repository ) -> Result<()>
{
	let mut index = repo.index()?;


	let ignored: Vec<PathBuf> = index

		.iter()
		.filter_map( |e| String::from_utf8( e.path ).ok() )
		.map( PathBuf::from )
		.filter( |p| repo.status_should_ignore(p).unwrap_or( false ) )
		.collect();


	for path in &ignored
	{
		warn!( "{}: ignored now, removed from the repo (it stays in the tree, and in older commits)", path.display() );
		index.remove_path( path )?;
	}


	if !ignored.is_empty() { index.write()? }

	Ok(())
}
