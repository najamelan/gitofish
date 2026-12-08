//! SYNC (spec §2.2): make the bare repo show exactly what is deployed (P3).
//!
//! 1. Commit whatever changed in the tree (P2): server changes are recorded, never lost or hidden.
//! 2. Compare the tree's deploy branch with the bare repo's, and push when the tree has something the
//!    bare repo lacks, force-pushing when they diverged: the deployed files are the truth.
//
use crate     :: { import::*, Identity, Target, REMOTE } ;
use std::cell :: RefCell                                 ;


/// The message of server commits. The commit itself lists the files.
//
pub const MESSAGE: &str = "SECURITY: New/Modified files appeared on server";


/// What SYNC did.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub struct SyncOutcome
{
	/// The server commit made, if anything had changed.
	//
	pub committed: Option<Oid>,

	/// How the tree's deploy branch related to the bare repo's, before any push. `None` when there is
	/// no tree yet.
	//
	pub relation: Option<Relation>,
}



/// How the tree's deploy branch relates to the bare repo's (spec §2.2 SYNC step 3).
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub enum Relation
{
	/// Same commit: nothing to push.
	//
	Equal,

	/// The bare repo contains the tree's commit: nothing to push. Normal for submodules (H6).
	//
	Behind,

	/// The tree contains the bare repo's commit: push.
	//
	Ahead,

	/// Neither contains the other: force-push, the tree is the truth (P3).
	//
	Diverged,

	/// The bare repo has no deploy branch: push.
	//
	Absent,
}



/// SYNC one repo (submodules: later, spec §2.2 "deepest first").
///
/// Before the first deploy there is no git dir: nothing to sync.
//
pub fn sync( target: &Target, identity: &Identity ) -> Result<SyncOutcome>
{
	if !target.git_dir.exists()
	{
		debug!( "sync {}: no git dir yet, nothing to sync", target.name );

		return Ok( SyncOutcome { committed: None, relation: None } );
	}


	let repo      = target.open()?;
	let committed = commit_changes( &repo, target, identity )?;
	let relation  = push_if_needed( &repo, target )?;

	Ok( SyncOutcome { committed, relation: Some( relation ) } )
}



/// SYNC step 2: commit everything `git add --all` would record (P2). Returns the new commit, if any.
///
/// The tree must be on the deploy branch: anything else means someone changed the repo by hand, and
/// gitofish refuses to guess (P6).
//
pub(crate) fn commit_changes( repo: &Repository, target: &Target, identity: &Identity ) -> Result< Option<Oid> >
{
	let head = repo.head().context( "reading HEAD of the tree" )?;


	if head.name().ok() != Some( target.branch_ref().as_str() )
	{
		bail!( "the tree of '{}' is not on branch '{}'", target.name, target.branch );
	}


	let mut options = StatusOptions::new();

	options.include_untracked( true ).recurse_untracked_dirs( true ).include_ignored( false );


	if repo.statuses( Some( &mut options ) )?.is_empty()
	{
		return Ok( None );
	}


	// add_all adds new and modified files, update_all records deletions: together `git add --all`.
	// Both respect .gitignore.
	//
	let mut index = repo.index()?;

	index.add_all( ["*"], IndexAddOption::DEFAULT, None )?;
	index.update_all( ["*"], None )?;
	index.write()?;

	let tree   = repo.find_tree( index.write_tree()? )?;
	let parent = head.peel_to_commit()?;


	// The status can report changes that record nothing, e.g. a file mode git doesn't track.
	//
	if tree.id() == parent.tree_id()
	{
		return Ok( None );
	}


	let signature = Signature::now( &identity.name, &identity.email )?;

	let id = repo.commit( Some("HEAD"), &signature, &signature, MESSAGE, &tree, &[&parent] )?;

	warn!( "{}: files changed on the server, committed as {id}", target.name );

	Ok( Some(id) )
}



/// SYNC step 3: push the tree's deploy branch when the bare repo lacks something of it.
///
/// The comparison uses the bare repo's real current branch, listed from the remote, never a
/// possibly stale remote-tracking ref.
//
fn push_if_needed( repo: &Repository, target: &Target ) -> Result<Relation>
{
	let local = repo

		.find_branch( &target.branch, BranchType::Local )?
		.get()
		.target()
		.ok_or_else( || anyhow!( "branch '{}' of the tree is a symbolic ref", target.branch ) )?;


	let bare     = remote_branch( repo, target )?;
	let relation = relation( repo, target, local, bare )?;

	debug!( "sync {}: tree {local}, bare {bare:?}: {relation:?}", target.name );

	let refspec = match relation
	{
		Relation::Equal   |
		Relation::Behind => return Ok( relation ),
		Relation::Ahead   |
		Relation::Absent   => format!( "{0}:{0}" , target.branch_ref() ) ,
		Relation::Diverged => format!( "+{0}:{0}", target.branch_ref() ) ,
	};

	push( repo, target, &refspec )?;


	if relation == Relation::Diverged
	{
		warn!( "{}: the deploy branch had diverged from the deployed files, force-pushed", target.name );
	}


	Ok( relation )
}



/// The commit the bare repo's deploy branch points to, if it has one.
//
fn remote_branch( repo: &Repository, target: &Target ) -> Result< Option<Oid> >
{
	let mut remote = repo.find_remote( REMOTE )?;

	remote.connect( Direction::Fetch ).with_context( || format!( "connecting to gitolite for '{}'", target.name ) )?;

	let wanted = target.branch_ref();
	let oid    = remote.list()?.iter().find( |head| head.name() == wanted ).map( |head| head.oid() );

	remote.disconnect()?;

	Ok(oid)
}



/// Work out the [`Relation`]. When the bare repo's commit is not in the tree, fetch it: it may be
/// ahead (a submodule) or have diverged, and only the commit graph can tell.
//
fn relation( repo: &Repository, target: &Target, local: Oid, bare: Option<Oid> ) -> Result<Relation>
{
	let Some( bare ) = bare

	else
	{
		return Ok( Relation::Absent );
	};


	if bare == local
	{
		return Ok( Relation::Equal );
	}


	if !repo.odb()?.exists( bare )
	{
		fetch_commit( repo, target, bare )?;
	}


	Ok
	(
		if repo.graph_descendant_of( bare, local )? { Relation::Behind }

		else if repo.graph_descendant_of( local, bare )? { Relation::Ahead }

		else { Relation::Diverged }
	)
}



/// Fetch one commit by hash (spec §2.4). It needs no ref on the bare repo: with
/// `uploadpack.allowAnySHA1InWant` gitolite serves it even before any ref points to it (§91 X-11).
//
pub(crate) fn fetch_commit( repo: &Repository, target: &Target, oid: Oid ) -> Result<()>
{
	let mut remote = repo.find_remote( REMOTE )?;


	remote

		.fetch( &[oid.to_string()], None, None )
		.with_context( || format!( "fetching {oid} from '{}'", target.name ) )?;


	repo.find_commit(oid).with_context( || format!( "commit {oid} of '{}' after fetching it", target.name ) )?;

	Ok(())
}



/// Push one refspec. libgit2 reports a ref the server refused through a callback, not as an error of
/// `push`: collect it and fail.
//
fn push( repo: &Repository, target: &Target, refspec: &str ) -> Result<()>
{
	let rejected = RefCell::new( None );
	let mut cb   = RemoteCallbacks::new();


	cb.push_update_reference( |name, status|
	{
		if let Some( status ) = status
		{
			*rejected.borrow_mut() = Some( format!( "{name}: {status}" ) );
		}


		Ok(())
	});


	// In a block: the callbacks borrow `rejected` until the options are dropped.
	//
	{
		let mut options = PushOptions::new();
		options.remote_callbacks(cb);

		repo

			.find_remote(  REMOTE                          )?
			.push       ( &[refspec], Some( &mut options ) )
			.with_context( || format!( "pushing {refspec} to '{}'", target.name ) )?;
	}


	if let Some( reason ) = rejected.into_inner()
	{
		bail!( "gitolite refused the push of '{}': {reason}", target.name );
	}


	info!( "{}: pushed {refspec}", target.name );

	Ok(())
}
