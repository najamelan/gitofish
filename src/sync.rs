//! SYNC (spec §2.2): make the bare repos show exactly what is deployed (P3).
//!
//! 1. In each repo of the tree, deepest first, commit whatever changed (P2): server changes are
//!    recorded, never lost or hidden. Deepest first, so that a parent records the new commits of its
//!    submodules.
//! 2. In each repo, compare its deploy branch with its gitolite repo's, and push when the tree has
//!    something the bare repo lacks, force-pushing when they diverged: the deployed files are the truth.
//
use
{
	crate :: { import::*, hardening, ignored, lock::{ self, Holder }, permissions::{ self, TreeOwner } } ,
	crate :: { record, reported::OWNERS, submodule::{ self, Node }, Identity, Target, REMOTE           } ,
};



use std::cell::RefCell;


/// The message of server commits. The commit itself lists the files.
//
pub const MESSAGE: &str = "SECURITY: New/Modified files appeared on server";


/// What SYNC did, per repo.
//
#[ derive( Debug, Clone, PartialEq, Eq, Default ) ]
//
pub struct SyncOutcome
{
	/// Each repo of the tree, deepest first, the superproject last. Empty when there is no tree yet.
	//
	pub repos: Vec<RepoSync>,
}


/// What SYNC did in one repo.
//
#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
pub struct RepoSync
{
	/// The path of the repo in the tree, `""` for the superproject.
	//
	pub path: String,

	/// The server commit made, if anything had changed.
	//
	pub committed: Option<Oid>,

	/// How its deploy branch related to its gitolite repo's, before any push.
	//
	pub relation: Relation,
}



impl SyncOutcome
{
	/// The superproject's result, `None` when there was no tree.
	//
	pub fn root( &self ) -> Option<&RepoSync>
	{
		self.repos.last()
	}


	/// The superproject's server commit.
	//
	pub fn committed( &self ) -> Option<Oid>
	{
		self.root().and_then( |r| r.committed )
	}


	/// The superproject's relation to its gitolite repo, `None` when there was no tree.
	//
	pub fn relation( &self ) -> Option<Relation>
	{
		self.root().map( |r| r.relation )
	}


	/// The result of the repo at `path` in the tree (`""`: the superproject).
	//
	pub fn get( &self, path: &str ) -> Option<&RepoSync>
	{
		self.repos.iter().find( |r| r.path == path )
	}
}



/// How a repo's deploy branch relates to its gitolite repo's (spec §2.2 SYNC step 3).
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



/// SYNC a tree and all its submodules.
///
/// Before the first deploy there is no git dir: nothing to sync.
//
pub fn sync( target: &Target, identity: &Identity ) -> Result<SyncOutcome>
{
	sync_with( target, identity, MESSAGE )
}


/// SYNC, with `message` for the server commits: those of a package install or an adoption say what
/// they are (spec §7.6, §7.8).
//
pub fn sync_with( target: &Target, identity: &Identity, message: &str ) -> Result<SyncOutcome>
{
	sync_inner( target, identity, message, false )
}


/// SYNC for the adoption (spec §7.6): its git dir has no commit yet, and the first SYNC makes it.
//
pub(crate) fn sync_first( target: &Target, identity: &Identity, message: &str ) -> Result<SyncOutcome>
{
	sync_inner( target, identity, message, true )
}



fn sync_inner( target: &Target, identity: &Identity, message: &str, first: bool ) -> Result<SyncOutcome>
{
	if !target.git_dir.exists()
	{
		debug!( "sync {}: no git dir yet, nothing to sync", target.name );

		return Ok( SyncOutcome::default() );
	}


	// RECOVER deals with the record of a deploy first (spec §6.3): this would record a half-finished
	// checkout as a server change.
	//
	if record::read( target )?.is_some()
	{
		bail!( "'{}' has the record of a deploy that didn't end: it must be recovered before SYNC", target.name );
	}


	let root = target.open()?;


	// A tree whose first deploy failed (spec §6.1 E29): its files aren't anything deployed, and there is
	// nothing to compare them with. The next first push overwrites them.
	//
	if    !first
	   &&  root.find_reference( &target.branch_ref() ).is_err()
	{
		debug!( "sync {}: the deploy branch has no commit yet, nothing to sync", target.name );

		return Ok( SyncOutcome::default() );
	}


	hardening::remove_stale_git_locks( &target.git_dir )?;

	let nodes = submodule::walk( root, &target.name )?;

	record_owner_changes( target, &nodes, true )?;

	let committed = commit_all( &nodes, &target.branch, identity, message )?;
	let mut repos = Vec::with_capacity( nodes.len() );


	for (node, committed) in nodes.iter().zip( committed )
	{
		let relation = push_if_needed( node, &target.branch )?;

		repos.push( RepoSync
		{
			path     : node.path.clone() ,
			committed                    ,
			relation                     ,
		});
	}


	ignored::report( target, &nodes );

	Ok( SyncOutcome { repos } )
}



/// SYNC with `message`, under the repo lock, held by this process: a commit outside any gitolite
/// operation, as the installer's own changes to `/etc` (spec §3.6). Waits for an operation that holds
/// the lock.
//
pub fn sync_locked( target: &Target, identity: &Identity, message: &str ) -> Result<SyncOutcome>
{
	let holder = Holder::of_transaction( &std::process::id().to_string() )?;

	record::lock_and_recover( target, holder )?;

	let synced   = sync_with( target, identity, message );
	let released = lock::release( &target.lock, holder );

	synced.and_then( |outcome| released.map( |()| outcome ) )
}



/// Record what changed on the server in `.gitofish.yml`, before the commit that will include it: in a
/// tree owned by root owners and modes (spec §7.5), in a content tree modes, with a changed group
/// refused (§2.2 SYNC step 1). With `report`, the tracked files the file owner doesn't own are reported.
//
pub(crate) fn record_owner_changes( target: &Target, nodes: &[Node], report: bool ) -> Result<()>
{
	match target.owner
	{
		TreeOwner::Root { uid, gid } =>
		{
			permissions::record_changes( &target.open()?, &target.tree, uid, gid )?;
		}

		TreeOwner::Content =>
		{
			let Some( root ) = nodes.last()

			else
			{
				return Ok(());
			};


			let paths = permissions::paths_to_track( nodes )?;
			let uid   = nix::unistd::geteuid().as_raw();


			let foreign =

				permissions::record_content_changes( &root.repo, &target.tree, paths, uid, target.runtime_gid()? )?;


			if report
			{
				let name = |uid: u32|
				{
					nix::unistd::User::from_uid( nix::unistd::Uid::from_raw(uid) ).ok().flatten().map_or
					(
						uid.to_string() ,
						|u| u.name      ,
					)
				};

				OWNERS.tell_new
				(
					target,
					Ok(foreign
						.iter()
						.map(|(p, u)| format!( "{p} ({})", name(*u) ))
						.collect()),
				);
			}
		}
	}


	Ok(())
}



/// SYNC step 2 in each repo, deepest first. Returns the server commit of each repo, in the same order.
//
pub(crate) fn commit_all( nodes: &[Node], branch: &str, identity: &Identity, message: &str )

	-> Result<Vec< Option<Oid> >>
{
	nodes.iter().map( |node| commit_changes( node, branch, identity, message ) ).collect()
}



/// SYNC step 2 in one repo: commit everything `git add --all` would record (P2). Returns the new
/// commit, if any.
///
/// The repo must be on the deploy branch: anything else means someone changed it by hand, and gitofish
/// refuses to guess (P6).
//
pub(crate) fn commit_changes( node: &Node, branch: &str, identity: &Identity, message: &str ) -> Result< Option<Oid> >
{
	let repo = &node.repo;


	let head = repo

		.find_reference( "HEAD" )
		.with_context( || format!( "reading HEAD of {}", node.label ) )?
		.symbolic_target()
		.ok()
		.flatten()
		.map( String::from );


	if head.as_deref() != Some( format!("refs/heads/{branch}").as_str() )
	{
		bail!( "{} is not on branch '{branch}'", node.label );
	}


	let mut options = StatusOptions::new();

	options.include_untracked( true ).recurse_untracked_dirs( true ).include_ignored( false );

	let mut index = repo.index()?;

	// Before looking for changes: a file marked assume-unchanged or skip-worktree would be skipped
	// (spec §6.2).
	//
	hardening::clear_index_bits( &mut index )?;
	hardening::check_not_emptied( repo, &index, &node.label )?;

	let gitlinks = submodule::moved_gitlinks( repo, &index )?;
	let statuses = repo.statuses( Some(&mut options) )?;


	// A git repo made in the tree (spec §6.1 E6): `git add` would record only a gitlink, and its files
	// would stay invisible to the developer. libgit2 lists it as an untracked directory.
	//
	if let Some( nested ) =

		statuses.iter().filter_map( |s| s.path().ok().map( String::from ) ).find( |p| p.ends_with('/') )
	{
		bail!
		(
			"{}: a git repo appeared in the tree at '{nested}': its files would be hidden from the developer, remove its .git (spec §6.1 E6)",
			node.label
		);
	}


	if gitlinks.is_empty() && statuses.is_empty()
	{
		return Ok( None );
	}


	drop( statuses );

	// add_all adds new and modified files, update_all records deletions: together `git add --all`.
	// Both respect .gitignore.
	//
	index.add_all( ["*"], IndexAddOption::DEFAULT, None )?;
	index.update_all( ["*"], None )?;


	// A submodule is recorded at the commit its HEAD points to. add_all does that only through the
	// submodule's `.git` gitfile, which GTF_REMOVE_DOT_GIT deletes: set them here, from the git dirs.
	//
	for entry in gitlinks
	{
		index.add( &entry )?;
	}


	index.write()?;

	let tree = repo.find_tree( index.write_tree()? )?;

	// None: the branch has no commit yet, as in a git dir made to adopt a tree (spec §7.6).
	//
	let parent = match repo.head()
	{
		Ok( head ) => Some( head.peel_to_commit()? )                ,
		Err(e) if e.code() == git2::ErrorCode::UnbornBranch => None ,
		Err(e) => return Err( e.into() )                            ,
	};


	// The status can report changes that record nothing: a file mode git doesn't track, or a submodule
	// with changes of its own, which its own commit records.
	//
	if parent.as_ref().is_some_and( |p| tree.id() == p.tree_id() )
	{
		return Ok( None );
	}


	let signature = Signature::now( &identity.name, &identity.email )?;

	let id = repo.commit
	(
		Some("HEAD")                       ,
		&signature                         ,
		&signature                         ,
		message                            ,
		&tree                              ,
		&parent.iter().collect::<Vec<_>>() ,
	)?;

	warn!( "{}: committed {id}: {message}", node.label );

	Ok(Some(id))
}



/// SYNC step 3: push the deploy branch when the bare repo lacks something of it.
///
/// The comparison uses the bare repo's real current branch, listed from the remote, never a
/// possibly stale remote-tracking ref.
//
fn push_if_needed( node: &Node, branch: &str ) -> Result<Relation>
{
	let repo = &node.repo;


	let local = repo

		.find_branch( branch, BranchType::Local )?
		.get()
		.target()
		.ok_or_else( || anyhow!( "branch '{branch}' of {} is a symbolic ref", node.label ) )?;


	let branch_ref = format!( "refs/heads/{branch}" );
	let bare       = remote_branch( node, &branch_ref )?;
	let relation   = relation( node, local, bare )?;

	debug!( "sync {}: tree {local}, bare {bare:?}: {relation:?}", node.label );


	let refspec = match relation
	{
		Relation::Equal   |
		Relation::Behind => return Ok( relation ),

		Relation::Ahead   |
		Relation::Absent => format!( "{branch_ref}:{branch_ref}" ),

		Relation::Diverged => format!( "+{branch_ref}:{branch_ref}" )
	};


	push( node, &refspec )?;


	if relation == Relation::Diverged
	{
		warn!( "{}: the deploy branch had diverged from the deployed files, force-pushed", node.label );
	}


	Ok( relation )
}



/// The commit the bare repo's deploy branch points to, if it has one.
//
pub(crate) fn remote_branch( node: &Node, branch_ref: &str ) -> Result< Option<Oid> >
{
	let mut remote = node.repo.find_remote( REMOTE )?;

	remote.connect( Direction::Fetch ).with_context( || format!( "connecting to gitolite for {}", node.label ) )?;

	let oid = remote.list()?.iter().find( |head| head.name() == branch_ref ).map( |head| head.oid() );

	remote.disconnect()?;

	Ok(oid)
}



/// Work out the [`Relation`]. When the bare repo's commit is not in the tree, fetch it: it may be
/// ahead (a submodule) or have diverged, and only the commit graph can tell.
//
fn relation( node: &Node, local: Oid, bare: Option<Oid> ) -> Result<Relation>
{
	let repo = &node.repo;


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
		fetch_commit( node, bare )?;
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
pub(crate) fn fetch_commit( node: &Node, oid: Oid ) -> Result<()>
{
	let mut remote = node.repo.find_remote( REMOTE )?;

	remote.fetch( &[oid.to_string()], None, None ).with_context( || format!( "fetching {oid} for {}", node.label ) )?;

	node.repo.find_commit(oid).with_context( || format!( "commit {oid} of {} after fetching it", node.label ) )?;

	Ok(())
}



/// Push one refspec. libgit2 reports a ref the server refused through a callback, not as an error of
/// `push`: collect it and fail.
//
fn push( node: &Node, refspec: &str ) -> Result<()>
{
	let rejected = RefCell::new( None );
	let mut cb   = RemoteCallbacks::new();


	cb.push_update_reference( |name, status|
	{
		if let Some( status ) = status
		{
			*rejected.borrow_mut() = Some( format!("{name}: {status}") );
		}


		Ok(())
	});


	// In a block: the callbacks borrow `rejected` until the options are dropped.
	//
	{
		let mut options = PushOptions::new();
		options.remote_callbacks(cb);

		node

			.repo
			.find_remote( REMOTE )?
			.push( &[refspec], Some(&mut options) )
			.with_context( || format!( "pushing {refspec} for {}", node.label ) )?;
	}


	if let Some( reason ) = rejected.into_inner()
	{
		// git may leave its ref lock behind when it fails to update a ref (spec §6.1 E39, §91.4). It is the
		// hosting user's file: the file owner can't remove it.
		//
		let hint = match reason.contains( "failed to update ref" )
		{
			true  => ". If the bare repo has a stale `<ref>.lock` under refs/, an admin must remove it",
			false => ""
		};

		bail!( "gitolite refused the push of {}: {reason}{hint}", node.label );
	}


	info!( "{}: pushed {refspec}", node.label );

	Ok(())
}
