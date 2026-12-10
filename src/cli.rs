//! Command line: one subcommand per place gitolite calls gitofish from (spec §2.3).
//!
//! The triggers and the hook pass everything as arguments, because sudo resets the environment and
//! gitofish keeps no environment variable through it (spec §5.3 T1). See installer/files/gitolite/.
//
use crate::import :: *                            ;
use clap          :: { Args, Parser, Subcommand } ;


static VERSION: &str = const_format::formatcp!
(
	"{} (commit {})"                                ,
	clap::crate_version!()                          ,
	git_version::git_version!(fallback = "unknown") ,
);


/// Keep a deployed work tree and its gitolite repo in sync. Called by gitolite, as the file owner.
//
#[ derive( Parser, Debug ) ]
#[ command( name = "gitofish", version = VERSION ) ]
//
pub struct CliArgs
{
	/// The server configuration.
	//
	#[ arg( long, global = true, default_value = crate::config::DEFAULT_PATH ) ]
	//
	pub config: PathBuf,

	/// What to do.
	//
	#[ command( subcommand ) ]
	//
	pub command: Command,
}



/// The subcommands.
//
#[ derive( Subcommand, Debug ) ]
//
pub enum Command
{
	/// gitolite's PRE_GIT trigger: take the lock, then SYNC.
	//
	PreGit
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,

		/// The gitolite transaction (`GL_TID`), which holds the lock until POST_GIT.
		//
		#[ arg( long ) ]
		//
		transaction: String,

		/// The gitolite user of the operation (`GL_USER`).
		//
		#[ arg( long ) ]
		//
		user: String,

		/// `R` or `W`.
		//
		#[ arg( long ) ]
		//
		access: String,

		/// `git-upload-pack`, `git-receive-pack` or `git-upload-archive`.
		//
		#[ arg( long ) ]
		//
		verb: String,
	},

	/// The `reference-transaction` hook, `prepared` state: DEPLOY a push to the deploy branch.
	/// Reads the hook's `<old> <new> <ref>` lines on stdin.
	//
	Deploy
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,

		/// The gitolite transaction (`GL_TID`), which must hold the lock.
		//
		#[ arg( long ) ]
		//
		transaction: String,

		/// The gitolite user of the operation (`GL_USER`).
		//
		#[ arg( long ) ]
		//
		user: String,
	},

	/// The `reference-transaction` hook, `committed` state: the deploy branch moved, the deploy is final.
	/// Runs its actions (spec §8.3) and removes the deploy record (§6.3). Reads the same lines on stdin.
	//
	Committed
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,

		/// The gitolite transaction (`GL_TID`).
		//
		#[ arg( long ) ]
		//
		transaction: String,
	},

	/// Adopt a tree that exists, as root: `/etc` (spec §7.6). Run by the installer, after it moved an
	/// existing git dir out of the tree.
	//
	Adopt
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,
	},

	/// RECOVER, under the repo lock (spec §6.3): finish or undo a deploy that didn't end, and nothing
	/// else. For an admin at the server's console, when a crash left a broken file live that keeps
	/// anyone from logging in (spec §6.7 E50).
	//
	Recover
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,
	},

	/// apt's hooks in a tree that belongs to root (spec §7.8): `pre` before dpkg runs, `post` after.
	/// Never fails: errors are reported, and the next SYNC records the changes.
	//
	Apt
	{
		/// `pre` or `post`.
		//
		#[ arg( value_enum ) ]
		//
		step: AptStep,

		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,
	},

	/// Commit what changed in the tree with `message`, under the repo lock, and push it: the installer's
	/// own changes to `/etc` (spec §3.6).
	//
	Commit
	{
		/// The commit message.
		//
		#[ arg( long ) ]
		//
		message: String,

		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,
	},

	/// The periodic check (spec §9): SYNC without a git operation, skipping a repo whose lock is held,
	/// then notify new `SECURITY` commits. Run by the watch timer, as the file owner.
	//
	Watch
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,
	},

	/// gitolite's POST_GIT trigger: SYNC, then release the lock.
	//
	PostGit
	{
		/// The repo.
		//
		#[ command( flatten ) ]
		//
		repo: RepoArgs,

		/// The gitolite transaction (`GL_TID`) that holds the lock.
		//
		#[ arg( long ) ]
		//
		transaction: String,
	},
}



/// The step of apt's hooks.
//
#[ derive( clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub enum AptStep
{
	/// `DPkg::Pre-Invoke`.
	//
	Pre,

	/// `DPkg::Post-Invoke`.
	//
	Post,
}



/// The repo, from its gitolite options. An empty value means the option is not set.
//
#[ derive( Args, Debug, Clone ) ]
//
pub struct RepoArgs
{
	/// The repo's name in gitolite (`GL_REPO`).
	//
	#[ arg( long ) ]
	//
	pub repo: String,

	/// The work tree (`GTF_TREE`).
	//
	#[ arg( long ) ]
	//
	pub tree: PathBuf,

	/// The git dir (`GTF_GITDIR`). Default: `<git_dirs>/<repo>.git` from the server configuration.
	//
	#[ arg( long, default_value = "" ) ]
	//
	pub git_dir: String,

	/// The deploy branch (`GTF_BRANCH`). Default: `deploy`.
	//
	#[ arg( long, default_value = "" ) ]
	//
	pub branch: String,

	/// The group the tree is given to (`GTF_RUNTIME_GROUP`).
	//
	#[ arg( long, default_value = "" ) ]
	//
	pub runtime_group: String,

	/// Delete the `.git` gitfiles in the tree (`GTF_REMOVE_DOT_GIT`): `true` or `false`.
	//
	// `action = Set`: for a bool, clap would otherwise make a flag that takes no value, and the triggers
	// always pass one.
	//
	#[ arg( long, default_value = "", value_parser = parse_flag, action = clap::ArgAction::Set ) ]
	//
	pub remove_dot_git: bool,
}



/// A yes/no gitolite option. Anything unexpected is an error rather than a guess.
//
fn parse_flag( value: &str ) -> Result<bool>
{
	match value
	{
		""       |
		"0"      |
		"false"  |
		"no"    => Ok( false ),

		"1"     |
		"true"  |
		"yes"  => Ok( true ),

		other => bail!( "expected true or false, got '{other}'" )
	}
}
