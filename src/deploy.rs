//! DEPLOY and CREATE (spec §2.2): check out a pushed commit before the bare repo's ref moves (P8).
//!
//! Runs in the `reference-transaction` hook, in the `prepared` state: gitolite has authorised the
//! push, the pushed objects are in the bare repo, but its deploy branch still points to `old`. An
//! error here fails the developer's push, so the tree and the bare repo stay in step.
//
use
{
	crate :: { import::*, actions, claim, hardening, permissions::{ self, Rules, TreeOwner }                        } ,
	crate :: { record::{ self, Record, State }, submodule::{ self, Node }, sync, validate, Identity, Target, REMOTE } ,
};



/// Deploy `new` to the tree of `target`, with all its submodules. `old` is the commit the bare repo's
/// deploy branch points to, or zero on the first push.
///
/// Every step names commits by hash, never by a branch of the bare repo: during the deploy, the bare
/// repo's branch still points to `old`.
//
pub fn deploy( target: &Target, identity: &Identity, old: Oid, new: Oid ) -> Result<()>
{
	info!( "{}: deploying {new} (was {old})", target.name );

	// Before anything is created: a repo checked out elsewhere already (as a submodule) is refused
	// (spec Q65).
	//
	claim::claim( &target.claims, &target.name, &target.name )?;
	hardening::remove_stale_git_locks( &target.git_dir )?;

	let repo = match target.git_dir.exists()
	{
		true  => target.open()?    ,
		false => create( target )? ,
	};

	let root = Node
	{
		repo                       ,
		path : String::new()       ,
		label: target.name.clone() ,
	};

	// A tree whose deploy branch has no commit yet: created just now, or by a first deploy that failed.
	// There is nothing to keep or to restore.
	//
	let fresh = root.repo.find_reference( &target.branch_ref() ).is_err();


	if !fresh
	{
		check_at_old( &root.repo, target, old )?;

		// The runtime user isn't held by gitofish's lock: files may have changed since SYNC ran in
		// PRE_GIT, in any repo of the tree. Commit them and refuse the push, as in H5: POST_GIT pushes
		// the server commits, and the developer fetches and merges them. Deploying over them would lose
		// them.
		//
		let nodes = submodule::walk( target.open()?, &target.name )?;

		sync::record_owner_changes( target, &nodes, false )?;

		if sync::commit_all( &nodes, &target.branch, identity, sync::MESSAGE )?.iter().any( Option::is_some )
		{
			bail!( "files changed on the server during the push and are committed now: fetch, merge and push again" );
		}
	}


	sync::fetch_commit( &root, new )?;


	// A tree owned by root (spec §7): new files are created readable by root only, and get their modes
	// and owners from FIX-PERMISSIONS afterwards; a new `shadow` is never readable by others. Submodules
	// are not supported there.
	//
	if let TreeOwner::Root { .. } = target.owner
	{
		nix::sys::stat::umask( nix::sys::stat::Mode::from_bits_truncate(0o077) );

		if root.repo.find_commit(new)?.tree()?.get_path( Path::new(".gitmodules") ).is_ok()
		{
			bail!( "{new} has submodules: a tree that belongs to root can't have them (spec §7.2)" );
		}
	}


	if !fresh && !root.repo.graph_descendant_of( new, old )?
	{
		bail!( "{new} is not a fast-forward of {old}: refusing to deploy it" );
	}


	// What FIX-PERMISSIONS would refuse that new alone shows (spec §6.7 E44): refused now, before the
	// tree changes, rather than after the checkout and a restore.
	//
	check_rules( &root.repo, target, new )?;

	// The submodules of old: those new no longer has are removed.
	//
	let before = submodule::list( &root.repo )?;

	// From the first change to the tree on, any error restores old (§91 X-15). Before it, the deploy
	// record (spec §6.3): a crash from here on is finished or undone by the next operation. On a fresh
	// tree, old is zero in the record: undoing means forgetting the branch, whatever the bare repo has.
	//
	let mut record = Record
	{
		old  : if fresh { Oid::ZERO_SHA1 } else { old } ,
		new                                             ,
		state: State::Deploying                         ,
	};

	record::write( target, record )?;


	let error = match apply( &root, target, identity, old, new, fresh, &before )
	{
		// The `committed` state of the hook runs the actions and removes the record. If writing this
		// fails, the deploy fails and is undone below.
		//
		Ok(()) =>
		{
			match record::write( target, Record { state: State::Deployed, ..record } )
			{
				Ok(()) =>
				{
					info!( "{}: deployed {new}", target.name );
					return Ok(());
				}

				Err( error ) => error
			}
		}

		Err( error ) => error
	};


	// A first push leaves its files, but the tree counts as fresh again: otherwise the next SYNC would
	// find it ahead of the empty bare repo and push the commit whose push failed (spec §6.1 E29).
	//
	let undone = match fresh
	{
		true  => forget( &root.repo, target )       ,
		false => restore( &root, target, old, new ) ,
	};

	match undone
	{
		Ok(()) =>
		{
			record::remove( target )?;

			match fresh
			{
				true  => Err( error.context(format!("deploying {new} to a new tree (its files are left as they are)")) ) ,
				false => Err( error.context(format!("deploying {new}, the tree is restored to {old}"                )) ) ,
			}
		}

		// The record stays, and says so: every operation tries the restore again first (spec §6.3).
		//
		Err( undo ) =>
		{
			record.state = State::RestoreFailed;

			if let Err(e) = record::write( target, record ) { warn!( "{}: {e:#}", target.name ); }

			Err( error.context(format!("deploying {new}, and restoring the tree to {old} failed too: {undo:#}")) )
		}
	}
}



/// The hook's `committed` state (spec §6.1 E40): the bare repo's deploy branch moved to `new`, the deploy
/// is final. Run its actions (§8.3), then remove the deploy record. Here, not in POST_GIT, which gitolite
/// skips when the developer is gone (§91.4). The record goes only afterwards: a crash during the actions
/// is reported by the next RECOVER.
//
pub fn committed( target: &Target, new: Oid ) -> Result<()>
{
	let Some( done ) = record::read( target )?.filter( |r| r.new == new && r.state == State::Deployed )

	else
	{
		warn!( "{}: committed {new} without the record of its deploy", target.name );
		return Ok(());
	};


	if let TreeOwner::Root { .. } = target.owner
	{
		actions::run( target, done.old, done.new, actions::BUILT_IN )?;
	}


	record::remove( target )
}



/// Undo a first deploy that failed: the tree's deploy branch is removed, so that the tree counts as fresh
/// again (spec §6.1 E29). Its files stay: they are what the failed deploy left, and the next first push
/// overwrites them.
//
pub(crate) fn forget( repo: &Repository, target: &Target ) -> Result<()>
{
	match repo.find_reference( &target.branch_ref() )
	{
		Ok ( mut branch ) => branch.delete().with_context( || format!( "removing the deploy branch of {}", target.name ) ),
		Err( _          ) => Ok(())
	}
}



/// The tree must be where the bare repo is: SYNC made it so under the same lock. Anything else means
/// that something changed in between, and gitofish doesn't deploy over it (P6).
//
fn check_at_old( repo: &Repository, target: &Target, old: Oid ) -> Result<()>
{
	let at = repo.refname_to_id( &target.branch_ref() )?;


	if at != old
	{
		bail!
		(
			"the tree of '{}' is at {at}, not at {old} like the bare repo: run a fetch to sync it first",
			target.name
		);
	}


	Ok(())
}



/// The deploy steps that change the tree: DEPLOY steps 1–3 and 5, without the push of SYNC step 3.
///
/// That push can't happen here: the bare repo's deploy branch is locked by the transaction this hook
/// runs in. A commit made in step 5 is pushed by SYNC in the POST_GIT trigger, under the same lock.
//
#[ allow( clippy::too_many_arguments ) ]
//
fn apply
(
	root    : &Node             ,
	target  : &Target           ,
	identity: &Identity         ,
	old     :  Oid              ,
	new     :  Oid              ,
	fresh   :  bool             ,
	before  : &[submodule::Sub] ,
)
	-> Result<()>
{
	let mode = if fresh { Mode::Fresh } else { Mode::Deploy };

	checkout( &root.repo, &target.branch, new, mode )?;
	submodule::align( root, &target.name, &target.claims, &target.branch, mode, before )?;

	let nodes = finish( target, new, false )?;


	// A root tree (spec §7.7): what would lock people out fails the deploy, and old is restored.
	//
	if let TreeOwner::Root { .. } = target.owner
	{
		validate::validate( &target.tree, validate::ROOT_TREE, &target.lock.with_extension("validate-output") )?;
	}


	// The checks of on_deploy (spec §8.3), after the validators. Their actions run in POST_GIT, once
	// the deploy is final. A first deploy has no old: every path of new counts as changed.
	//
	let old     = if fresh { Oid::ZERO_SHA1 } else { old };
	let entries = actions::plan( &root.repo, target.owner, old, new, actions::BUILT_IN )?;

	actions::check( target, &entries, old, new )?;

	sync::commit_all( &nodes, &target.branch, identity, sync::MESSAGE )?;

	Ok(())
}



/// After every change to the tree, deploy or restore: CREATE step 3 (`GTF_REMOVE_DOT_GIT`) and
/// FIX-PERMISSIONS (CREATE step 4, DEPLOY step 4) with the rules of `commit`, the one now checked out.
/// Returns the repos of the tree, as they are now.
//
fn finish( target: &Target, commit: Oid, restoring: bool ) -> Result< Vec<Node> >
{
	let nodes   = submodule::walk( target.open()?, &target.name )?;
	let repo    = target.open()?;
	let rules   = Rules::of_commit( &repo, commit )?;
	let tracked = tracked( &repo, target, commit )?;


	if target.remove_dot_git
	{
		submodule::remove_gitfiles( &nodes )?;
	}


	let group = target.runtime_gid()?;


	match restoring
	{
		false => rules.apply( &target.tree, target.owner, &tracked, group )?           ,
		true  => rules.apply_restoring( &target.tree, target.owner, &tracked, group )? ,
	}


	Ok( nodes )
}



/// The paths FIX-PERMISSIONS sets in a root tree: those `commit` tracks. None in a content tree.
//
fn tracked( repo: &Repository, target: &Target, commit: Oid ) -> Result< HashSet<String> >
{
	match target.owner
	{
		TreeOwner::Root { .. } => permissions::tracked( repo, commit ) ,
		TreeOwner::Content     => Ok( Default::default() )             ,
	}
}


/// The rules of `new`, checked against the server before the tree changes (spec §6.7 E44).
//
fn check_rules( repo: &Repository, target: &Target, new: Oid ) -> Result<()>
{
	Rules::of_commit( repo, new )?.check( target.owner, &tracked(repo, target, new)? )
}



/// Back to `old` from a deploy of `new`, submodules included: those the failed deploy added are removed,
/// those it removed come back from gitolite.
///
/// The files `new` added are removed by name: the checkout may have stopped before git's index knew them
/// (a crash), and nothing else untracked goes (spec §6.7 E58).
//
pub(crate) fn restore( root: &Node, target: &Target, old: Oid, new: Oid ) -> Result<()>
{
	let now = submodule::list( &root.repo ).unwrap_or_default();

	remove_added( &root.repo, new, old )?;
	checkout( &root.repo, &target.branch, old, Mode::Restore )?;

	submodule::align
	(
		root           ,
		&target.name   ,
		&target.claims ,
		&target.branch ,
		Mode::Restore  ,
		&now           ,
	)?;

	finish( target, old, true )?;

	Ok(())
}



/// Remove from the work tree of `repo` the files `from` has and `to` doesn't, then the directories this
/// empties that `to` doesn't have. Submodules are left to [`submodule::align`]. A path through a symlink
/// is left alone: removing it could reach outside the tree.
//
fn remove_added( repo: &Repository, from: Oid, to: Oid ) -> Result<()>
{
	if from == to
	{
		return Ok(());
	}


	let Some( workdir ) = repo.workdir()

	else
	{
		return Ok(());
	};


	let to_tree = repo.find_commit(to)?.tree()?;


	// The record is written after `new` is fetched: missing, it was never checked out either.
	//
	let Ok( from_tree ) = repo.find_commit( from ).and_then( |c| c.tree() )

	else
	{
		warn!( "{}: {from} is not in the git dir, nothing of it to remove", repo.path().display() );
		return Ok(());
	};


	let diff = repo.diff_tree_to_tree( Some(&to_tree), Some(&from_tree), None )?;


	for delta in diff.deltas().filter( |d| d.status() == git2::Delta::Added )
	{
		let file = delta.new_file();

		if file.mode() == git2::FileMode::Commit { continue }


		let Some( path ) = file.path()

		else
		{
			continue;
		};


		if !path.components().all( |c| matches!( c, std::path::Component::Normal(_) ) )
		{
			continue;
		}


		let through_symlink = path

			.ancestors()
			.skip(1)
			.filter( |a| !a.as_os_str().is_empty() )
			.any( |a| fs::symlink_metadata( workdir.join(a) ).is_ok_and( |m| m.file_type().is_symlink() ) );


		if through_symlink { continue }

		let full = workdir.join( path );


		match fs::symlink_metadata( &full )
		{
			Ok( meta ) if !meta.is_dir() =>
			{
				fs::remove_file( &full ).with_context( || format!( "removing {}", full.display() ) )?
			}

			_ => continue
		}


		// The directories the deploy created, as long as they are empty now.
		//
		for dir in path.ancestors().skip(1).filter( |a| !a.as_os_str().is_empty() )
		{
			if    to_tree.get_path(dir).is_ok()
			   || fs::remove_dir( workdir.join(dir) ).is_err()
			{
				break;
			}
		}
	}


	Ok(())
}



/// How to check out.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub(crate) enum Mode
{
	/// A deploy over a synced tree: never overwrite a change that isn't committed. Such a change
	/// appeared after SYNC; the checkout fails, and with it the push.
	//
	Deploy,

	/// A repo without commits: whatever is in it came from a failed first deploy. Overwrite.
	//
	Fresh,

	/// Back to `old` after a failed deploy: overwrite, and remove files the failed deploy added.
	//
	Restore,
}



/// Check out `oid` and point the deploy branch at it, with HEAD on the deploy branch.
//
pub(crate) fn checkout( repo: &Repository, branch: &str, oid: Oid, mode: Mode ) -> Result<()>
{
	let commit      = repo.find_commit(oid)?;
	let mut builder = CheckoutBuilder::new();
	let branch_ref  = format!( "refs/heads/{branch}" );


	match mode
	{
		// Missing files are recreated: step 0 committed every change on the server just before, so a
		// file missing now is not a deletion to keep. A submodule that moved has an empty new folder.
		//
		Mode::Deploy =>
		{
			builder.safe().recreate_missing( true );
		}

		Mode::Fresh =>
		{
			builder.force();
		}

		// Not `remove_untracked`: in /etc, that removes every empty directory (`apt/preferences.d`), which
		// git can't track (spec §6.7 E58). What the failed deploy added goes by name.
		//
		Mode::Restore =>
		{
			if let Some( from ) = repo.head().ok().and_then( |h| h.target() )
			{
				remove_added( repo, from, oid )?;
			}


			builder.force();
		}
	}


	repo

		.checkout_tree( commit.as_object(), Some(&mut builder) )
		.with_context( || format!( "checking out {oid} in {}", repo.workdir().unwrap_or(repo.path()).display() ) )?;


	// `Repository::branch( …, force )` refuses to move the branch HEAD is on; a reference can (§91 X-14).
	//
	repo.reference( &branch_ref, oid, true, "gitofish: deploy" )?;
	repo.set_head( &branch_ref )?;

	Ok(())
}



/// CREATE (spec §2.2): a git dir for a tree that doesn't exist yet, without cloning, because on the
/// first push the bare repo has no refs (§91 X-3).
///
/// The tree must not exist, or be an empty directory, which keeps its owner and modes: admins can
/// pre-create it.
//
fn create( target: &Target ) -> Result<Repository>
{
	info!( "{}: creating the tree {}", target.name, target.tree.display() );


	match fs::read_dir( &target.tree )
	{
		Ok( mut entries ) =>
		{
			if entries.next().is_some()
			{
				bail!( "the tree {} exists and is not empty: refusing to deploy into it", target.tree.display() );
			}
		}

		Err(e) if e.kind() == io::ErrorKind::NotFound => create_tree_dir( target )?               ,
		Err(e) => return Err(e).with_context( || format!( "reading {}", target.tree.display() ) ) ,
	}


	// no_dotgit_dir: the git dir is the given path, not <path>/.git (§91 X-13). mkpath off: the parent
	// of the git dirs is the installer's, with its modes; don't create another one somewhere.
	//
	let mut options = RepositoryInitOptions::new();


	options

		.workdir_path ( &target.tree   )
		.initial_head ( &target.branch )
		.no_reinit    (  true          )
		.no_dotgit_dir(  true          )
		.mkpath       ( false          );


	let repo = Repository::init_opts( &target.git_dir, &options )

		.with_context( || format!( "creating the git dir {}", target.git_dir.display() ) )?;


	repo.remote( REMOTE, &target.remote_url )?;

	// Relative submodule URLs resolve against the remote of the current branch's upstream (§91 X-4).
	//
	let mut config = repo.config()?;

	config.set_str( &format!("branch.{}.remote", target.branch),  REMOTE              )?;
	config.set_str( &format!("branch.{}.merge" , target.branch), &target.branch_ref() )?;

	Ok( repo )
}



/// The tree directory: `2750`, the runtime group's (spec §5.4). setgid, so everything checked out in it
/// gets the runtime group too. Files get their modes from the umask `0027` that `main` sets.
//
fn create_tree_dir( target: &Target ) -> Result<()>
{
	use nix::unistd       :: { chown, Group                  } ;
	use std::os::unix::fs :: { DirBuilderExt, PermissionsExt } ;

	let name = target.runtime_group.as_deref().ok_or_else( ||
	{
		anyhow!( "repo '{}' has no GTF_RUNTIME_GROUP: gitofish doesn't know whom to give the tree to", target.name, )
	})?;

	let group = Group::from_name( name )?.ok_or_else( || anyhow!( "the runtime group '{name}' does not exist" ) )?;


	fs::DirBuilder::new()

		.mode        (  0o750       )
		.create      ( &target.tree )
		.with_context( || format!( "creating {}", target.tree.display() ) )?;


	chown( &target.tree, None, Some(group.gid) ).with_context( ||
	{
		format!( "giving {} to the group '{name}' (is the file owner a member?)", target.tree.display() )
	})?;

	// After the chown: changing the group may clear setgid.
	//
	fs::set_permissions( &target.tree, fs::Permissions::from_mode(0o2750) )?;

	Ok(())
}
