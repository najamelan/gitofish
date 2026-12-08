//! DEPLOY and CREATE (spec §2.2): check out a pushed commit before the bare repo's ref moves (P8).
//!
//! Runs in the `reference-transaction` hook, in the `prepared` state: gitolite has authorised the
//! push, the pushed objects are in the bare repo, but its deploy branch still points to `old`. An
//! error here fails the developer's push, so the tree and the bare repo stay in step.
//
use crate::{ import::*, sync, Identity, Target, REMOTE };



/// Deploy `new` to the tree of `target`. `old` is the commit the bare repo's deploy branch points to,
/// or zero on the first push.
///
/// Every step names commits by hash, never by a branch of the bare repo: during the deploy, the bare
/// repo's branch still points to `old`.
//
pub fn deploy( target: &Target, identity: &Identity, old: Oid, new: Oid ) -> Result<()>
{
	info!( "{}: deploying {new} (was {old})", target.name );

	let repo = match target.git_dir.exists()
	{
		true  => target.open()?    ,
		false => create( target )? ,
	};

	// A tree whose deploy branch has no commit yet: created just now, or by a first deploy that failed.
	// There is nothing to keep or to restore.
	//
	let fresh = repo.find_reference( &target.branch_ref() ).is_err();


	if !fresh
	{
		check_at_old( &repo, target, old )?;

		// The runtime user isn't held by gitofish's lock: files may have changed since SYNC ran in
		// PRE_GIT. Commit them and refuse the push, as in H5: POST_GIT pushes the server commit, and the
		// developer fetches and merges it. Deploying over them would lose them.
		//
		if let Some( commit ) = sync::commit_changes( &repo, target, identity )?
		{
			bail!( "files changed on the server during the push, committed as {commit}: fetch, merge and push again" );
		}
	}


	sync::fetch_commit( &repo, target, new )?;


	if !fresh && !repo.graph_descendant_of( new, old )?
	{
		bail!( "{new} is not a fast-forward of {old}: refusing to deploy it" );
	}


	// From the first change to the tree on, any error restores old (§91 X-15).
	//
	let result = apply( &repo, target, identity, new, fresh );


	if let Err( error ) = result
	{
		if fresh
		{
			return Err( error.context( format!( "deploying {new} to a new tree (left as it is)" ) ) );
		}


		return match checkout( &repo, target, old, Mode::Restore )
		{
			Ok(()) => Err( error.context( format!( "deploying {new}, the tree is restored to {old}" ) ) ),

			Err( undo ) => Err( error.context( format!( "deploying {new}, and restoring the tree to {old} failed too: {undo:#}" ) ) )
		};
	}


	info!( "{}: deployed {new}", target.name );

	Ok(())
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



/// The deploy steps that change the tree: DEPLOY steps 1–5, without the push of SYNC step 3.
///
/// That push can't happen here: the bare repo's deploy branch is locked by the transaction this hook
/// runs in. A commit made in step 5 is pushed by SYNC in the POST_GIT trigger, under the same lock.
//
fn apply( repo: &Repository, target: &Target, identity: &Identity, new: Oid, fresh: bool ) -> Result<()>
{
	checkout
	(
		repo                                           ,
		target                                         ,
		new                                            ,
		if fresh { Mode::Fresh } else { Mode::Deploy } ,
	)?;

	// Submodules (step 2, 3), FIX-PERMISSIONS (step 4) and GTF_REMOVE_DOT_GIT: later.

	sync::commit_changes( repo, target, identity )?;

	Ok(())
}



/// How to check out.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
enum Mode
{
	/// A deploy over a synced tree: never overwrite a change that isn't committed. Such a change
	/// appeared after SYNC; the checkout fails, and with it the push.
	//
	Deploy,

	/// A tree without commits: whatever is in it came from a failed first deploy. Overwrite.
	//
	Fresh,

	/// Back to `old` after a failed deploy: overwrite, and remove files the failed deploy added.
	//
	Restore,
}



/// Check out `oid` and point the deploy branch at it, with HEAD on the deploy branch.
//
fn checkout( repo: &Repository, target: &Target, oid: Oid, mode: Mode ) -> Result<()>
{
	let commit      = repo.find_commit(oid)?;
	let mut builder = CheckoutBuilder::new();


	match mode
	{
		Mode::Deploy =>
		{
			builder.safe();
		}

		Mode::Fresh =>
		{
			builder.force();
		}

		Mode::Restore =>
		{
			builder.force().remove_untracked( true );
		}
	}


	repo

		.checkout_tree( commit.as_object(), Some( &mut builder ) )
		.with_context( || format!( "checking out {oid} in {}", target.tree.display() ) )?;


	// `Repository::branch( …, force )` refuses to move the branch HEAD is on; a reference can (§91 X-14).
	//
	repo.reference( &target.branch_ref(), oid, true, "gitofish: deploy" )?;
	repo.set_head( &target.branch_ref() )?;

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
		.mkpath( false );


	let repo = Repository::init_opts( &target.git_dir, &options )

		.with_context( || format!( "creating the git dir {}", target.git_dir.display() ) )?;


	repo.remote( REMOTE, &target.remote_url )?;

	// Relative submodule URLs resolve against the remote of the current branch's upstream (§91 X-4).
	//
	let mut config = repo.config()?;

	config.set_str( &format!( "branch.{}.remote", target.branch ),  REMOTE              )?;
	config.set_str( &format!( "branch.{}.merge" , target.branch ), &target.branch_ref() )?;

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

		.mode  (  0o750       )
		.create( &target.tree )
		.with_context( || format!( "creating {}", target.tree.display() ) )?;


	chown( &target.tree, None, Some( group.gid ) ).with_context( ||
	{
		format!( "giving {} to the group '{name}' (is the file owner a member?)", target.tree.display() )
	})?;

	// After the chown: changing the group may clear setgid.
	//
	fs::set_permissions( &target.tree, fs::Permissions::from_mode(0o2750) )?;

	Ok(())
}
