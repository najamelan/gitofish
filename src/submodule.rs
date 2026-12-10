//! Submodules (spec §2.2): walking them for SYNC, and bringing them to the commits their parent records
//! for DEPLOY, recursively.
//!
//! Submodule repos are opened through their git dir, `<parent git dir>/modules/<name>`, with their work
//! tree set explicitly, never through the `.git` gitfile in the tree: `GTF_REMOVE_DOT_GIT` deletes those.
//!
//! Every submodule's remote is named `gitolite` too, and must resolve to `gitofish://gitolite/<repo>`:
//! a `.gitmodules` pointing elsewhere (a path on the server, another host) is refused, so the file owner
//! only ever fetches through gitolite.
//
use crate::{ import::*, claim, deploy::{ checkout, Mode }, hardening, sync, transport, REMOTE };


/// One repo of a tree: the superproject or a submodule, at any depth.
//
#[ allow( missing_debug_implementations ) ] // git2::Repository has no Debug.
//
pub struct Node
{
	/// The repository, with its work tree.
	//
	pub repo: Repository,

	/// Path in the tree, `""` for the superproject.
	//
	pub path: String,

	/// For messages: `<repo>` or `<repo>/<path>`.
	//
	pub label: String,
}


/// A submodule as its parent's work tree declares it (`.gitmodules`).
//
#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
pub(crate) struct Sub
{
	/// The submodule's name: its git dir is `<parent git dir>/modules/<name>`.
	//
	pub(crate) name: String,

	/// Its path in the parent's work tree.
	//
	pub(crate) path: PathBuf,
}



/// The submodules a repo's work tree declares. Names and paths are checked: they become paths of
/// directories gitofish creates and deletes.
//
pub(crate) fn list( repo: &Repository ) -> Result< Vec<Sub> >
{
	let mut subs = Vec::new();


	for sm in repo.submodules()?
	{
		let name = sm.name().map_err( |_| anyhow!( "a submodule name is not UTF-8" ) )?.to_string();
		let path = sm.path().to_path_buf();

		check_relative(  Path::new(&name), "submodule name" )?;
		check_relative( &path            , "submodule path" )?;

		subs.push( Sub { name, path } );
	}


	Ok( subs )
}



/// A path inside a directory: relative, no `..`, not empty.
//
fn check_relative( path: &Path, what: &str ) -> Result<()>
{
	use std::path::Component;

	let ok =    !path.as_os_str().is_empty()
	         &&  path.components().all( |c| matches!( c, Component::Normal(_) ) );

	if ok { Ok(()) }

	else { bail!( "invalid {what} '{}'", path.display() ) }
}


/// The git dir of a submodule.
//
fn git_dir( parent: &Repository, sub: &Sub ) -> PathBuf
{
	parent.path().join( "modules" ).join( &sub.name )
}


fn work_dir( parent: &Repository, sub: &Sub ) -> Result<PathBuf>
{
	Ok( parent.workdir().ok_or_else(|| anyhow!( "the parent repo has no work tree" ))?.join(&sub.path) )
}



/// Open a submodule's repo, `None` when it was never created.
//
fn open( parent: &Repository, sub: &Sub ) -> Result< Option<Repository> >
{
	let dir = git_dir( parent, sub );


	if !dir.exists()
	{
		return Ok( None );
	}


	// Opened as bare, then given its work tree: the one its config records (`core.worktree`) is where
	// the submodule was, and that is gone when the submodule moved. The config follows.
	//
	let repo     = Repository::open_bare( &dir ).with_context( || format!( "opening {}", dir.display() ) )?;
	let work_dir = work_dir( parent, sub )?;

	repo.set_workdir( &work_dir, false )?;

	hardening::check( &repo, &dir.display().to_string(), None )?;

	let recorded = repo.config()?.get_path( "core.worktree" ).ok();


	if recorded.as_deref() != Some( work_dir.as_path() )
	{
		repo.config()?.set_str( "core.worktree", &work_dir.to_string_lossy() )?;
	}


	Ok(Some( repo ))
}



/// All repos of a tree, deepest first, the superproject last (spec §2.2 "each repo, deepest first").
/// Submodules that were never created are not part of the tree.
//
pub fn walk( root: Repository, name: &str ) -> Result< Vec<Node> >
{
	let mut nodes = Vec::new();

	walk_into( &root, name, "", &mut nodes )?;

	nodes.push( Node
	{
		repo : root             ,
		path : String::new()    ,
		label: name.to_string() ,
	});

	Ok( nodes )
}



fn walk_into( parent: &Repository, name: &str, parent_path: &str, nodes: &mut Vec<Node> ) -> Result<()>
{
	for sub in list( parent )?
	{
		let Some( repo ) = open( parent, &sub )?

		else
		{
			continue;
		};


		let path = join( parent_path, &sub.path );

		walk_into( &repo, name, &path, nodes )?;

		nodes.push( Node { repo, label: format!( "{name}/{path}" ), path } );
	}


	Ok(())
}



fn join( parent_path: &str, path: &Path ) -> String
{
	match parent_path
	{
		"" => path.display().to_string()          ,
		p  => format!( "{p}/{}", path.display() ) ,
	}
}



/// DEPLOY steps 2 and 3: bring every submodule of `parent` to the commit `parent` records, recursively.
/// Submodules declared before (`before`) and no longer: their files and git dir are deleted.
///
/// `parent` is already checked out. The same function serves the deploy and the restore of `old`.
///
/// `place` is where `parent` is checked out, for the claims in `claims` (spec Q65): `website`,
/// `website/css`. Removed submodules release their claims first, so that a repo can move from one
/// submodule to another in the same deploy.
//
pub(crate) fn align( parent: &Node, place: &str, claims: &Path, branch: &str, mode: Mode, before: &[Sub] )

	-> Result<()>
{
	let now = list( &parent.repo )?;


	for gone in before.iter().filter( |b| !now.iter().any( |n| n.name == b.name ) )
	{
		remove( parent, place, claims, gone )?;
	}


	for sub in &now
	{
		align_one( parent, place, claims, sub, branch, mode )?;
	}


	Ok(())
}



fn align_one( parent: &Node, place: &str, claims: &Path, sub: &Sub, branch: &str, mode: Mode ) -> Result<()>
{
	let path  = join( &parent.path, &sub.path );
	let label = format!( "{}/{}", parent.label.split('/').next().unwrap_or_default(), path );


	// The commit the parent records for it.
	//
	let target = parent

		.repo
		.find_submodule( &sub.name )?
		.index_id()
		.ok_or_else( || anyhow!( "{label}: no commit recorded for the submodule" ) )?;


	let (url, name) = resolved_url( &parent.repo, sub, &label )?;
	let place       = format!( "{place}/{}", sub.name );

	claim::claim( claims, &name, &place ).with_context( || label.clone() )?;

	let (repo, mode) = match open( &parent.repo, sub )?
	{
		Some( repo ) => (repo, mode)                                                        ,
		None         => ( create( &parent.repo, sub, &url, branch, &label )?, Mode::Fresh ) ,
	};

	// The URL in .gitmodules may have changed.
	//
	repo.remote_set_url( REMOTE, &url )?;

	let node   = Node { repo, path, label };
	let before = list( &node.repo ).unwrap_or_default();


	if !node.repo.odb()?.exists( target )
	{
		sync::fetch_commit( &node, target )?;
	}


	checkout( &node.repo, branch, target, mode ).with_context( || format!( "checking out {}", node.label ) )?;

	align( &node, &place, claims, branch, mode, &before )
}



/// The submodule's URL from `.gitmodules`, resolved against the parent's remote (§91 X-16). It must
/// lead to a gitolite repo through gitofish's transport. Returns the URL and the name of that repo.
//
fn resolved_url( parent: &Repository, sub: &Sub, label: &str ) -> Result<(String, String)>
{
	let mut sm = parent.find_submodule( &sub.name )?;

	// Overwrite: the URL in .gitmodules may have changed since the submodule was first initialised.
	//
	sm.init( true )?;

	let url = parent.config()?.get_string( &format!("submodule.{}.url", sub.name) )?;

	match url.strip_prefix( &transport::url("") )
	{
		Some( repo ) if transport::check_repo_name( repo ).is_ok() => Ok( ( url.clone(), repo.to_string() ) ),

		_ =>
		{
			bail!( "{label}: the submodule URL '{url}' doesn't lead to a gitolite repo (use a relative URL like ../repo)" )
		}
	}
}



/// A new submodule: its git dir under the parent's, with the gitolite remote. Like CREATE, without
/// cloning: the commit is fetched by hash, as it need not be on any branch.
//
fn create( parent: &Repository, sub: &Sub, url: &str, branch: &str, label: &str ) -> Result<Repository>
{
	info!( "{label}: new submodule" );

	let dir      = git_dir( parent, sub );
	let work_dir = work_dir( parent, sub )?;

	fs::create_dir_all( &work_dir ).with_context( || format!( "creating {}", work_dir.display() ) )?;

	let mut options = RepositoryInitOptions::new();

	options.workdir_path( &work_dir ).initial_head( branch ).no_reinit( true ).no_dotgit_dir( true ).mkpath( true );

	let repo = Repository::init_opts( &dir, &options ).with_context( || format!( "creating {}", dir.display() ) )?;

	repo.remote( REMOTE, url )?;

	// Relative URLs of its own submodules resolve against this remote (§91 X-4).
	//
	let mut config = repo.config()?;

	config.set_str( &format!("branch.{branch}.remote"),  REMOTE                         )?;
	config.set_str( &format!("branch.{branch}.merge" ), &format!("refs/heads/{branch}") )?;

	Ok( repo )
}



/// A submodule the parent no longer declares: delete its files and its git dir (spec §2.2 DEPLOY 2).
/// Whatever changed in it was committed by DEPLOY step 0, and a restore brings it back from gitolite.
//
fn remove( parent: &Node, place: &str, claims: &Path, sub: &Sub ) -> Result<()>
{
	let work_dir = work_dir( &parent.repo, sub )?;
	let git_dir  = git_dir( &parent.repo, sub );

	info!( "{}: removing the submodule {}", parent.label, sub.path.display() );


	for dir in [&work_dir, &git_dir]
	{
		match fs::remove_dir_all(dir)
		{
			Err(e) if e.kind() != io::ErrorKind::NotFound =>
			{
				return Err(e).context( format!("removing {}", dir.display()) );
			}

			_ => {}
		}
	}


	// Release its claim, then forget its URL, so it is resolved afresh if it comes back.
	//
	let key = format!( "submodule.{}.url", sub.name );


	if let Some( repo ) =

		parent.repo.config()?.get_string( &key ).ok().as_deref().and_then( |u| u.strip_prefix( &transport::url("") ) )
	{
		claim::release( claims, repo, &format!("{place}/{}", sub.name) )?;
	}


	let _ = parent.repo.config()?.remove( &key );

	Ok(())
}



/// CREATE step 3 (`GTF_REMOVE_DOT_GIT`): delete the `.git` gitfile in the work tree of every repo, so
/// code running in the tree can't tell it is in a git repo. gitofish never needs them: it opens every
/// repo through its git dir.
///
/// Only a file is deleted. A `.git` directory would be a repo someone made by hand: refuse (P6).
//
pub fn remove_gitfiles( nodes: &[Node] ) -> Result<()>
{
	for node in nodes
	{
		let Some( work_dir ) = node.repo.workdir()

		else
		{
			continue;
		};


		let gitfile = work_dir.join( ".git" );

		match fs::symlink_metadata( &gitfile )
		{
			Ok( meta ) if meta.is_file() =>
			{
				fs::remove_file( &gitfile ).with_context( || format!( "removing {}", gitfile.display() ) )?
			}

			Ok(_) => bail!( "{}: {} is not a gitfile", node.label, gitfile.display() ),
			Err(e) if e.kind() == io::ErrorKind::NotFound => {}
			Err(e) => return Err(e).context( format!("reading {}", gitfile.display()) )
		}
	}


	Ok(())
}



/// The gitlinks of `index` whose submodule's HEAD has moved, updated to that HEAD: what `git add` of
/// the submodule would record. Read through the submodules' git dirs, so it works without the `.git`
/// gitfiles. Submodules never created are left as they are.
//
pub(crate) fn moved_gitlinks( parent: &Repository, index: &Index ) -> Result< Vec<IndexEntry> >
{
	let mut moved = Vec::new();


	for sub in list( parent )?
	{
		let Some( repo ) = open( parent, &sub )?

		else
		{
			continue;
		};


		let Some( mut entry ) = index.get_path( &sub.path, 0 )

		else
		{
			continue;
		};


		if entry.mode != 0o160000 { continue }

		let head = repo.head()?.peel_to_commit()?.id();

		if entry.id != head
		{
			entry.id = head;
			moved.push( entry );
		}
	}


	Ok( moved )
}
