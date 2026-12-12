//! A managed repo: everything gitofish needs to know about one tree and its gitolite repo.
//
use crate::{ import::*, hardening, permissions::TreeOwner, transport, ServerConfig };


/// One managed repo (spec §2.1 P1): a gitolite repo, its deploy branch, and the tree it is deployed to.
///
/// The fields come from the repo's gitolite options (`GTF_*`), passed as arguments by the triggers,
/// with the defaults of the server configuration filled in.
//
#[ derive( Debug, Clone ) ]
//
pub struct Target
{
	/// The repo's name in gitolite.
	//
	pub name: String,

	/// The work tree the deploy branch is checked out to (`GTF_TREE`).
	//
	pub tree: PathBuf,

	/// The git dir of the tree, kept apart from it (`GTF_GITDIR`). The runtime user can't read it.
	//
	pub git_dir: PathBuf,

	/// The deploy branch, without `refs/heads/` (`GTF_BRANCH`, default `deploy`).
	//
	pub branch: String,

	/// The group the tree is given to, so the runtime user can read it (`GTF_RUNTIME_GROUP`).
	/// Only needed to create the tree.
	//
	pub runtime_group: Option<String>,

	/// Delete the `.git` gitfiles in the tree, so code running there can't tell it is in a git repo
	/// (`GTF_REMOVE_DOT_GIT`).
	//
	pub remove_dot_git: bool,

	/// Where the claims of repos are (spec Q65): `<git_dirs>/claims`.
	//
	pub claims: PathBuf,

	/// The repo's lock file (spec §2.4, Q58): `<git_dirs>/<name>.lock`, next to the default git dirs and
	/// private to the file owner, also when `GTF_GITDIR` puts the git dir elsewhere.
	//
	pub lock: PathBuf,

	/// How long an operation waits for the lock (spec §6.4).
	//
	pub lock_timeout: std::time::Duration,

	/// The URL of the tree's remote: `gitofish://gitolite/<name>`, served by gitofish's transport.
	//
	pub remote_url: String,

	/// Who the tree belongs to (spec §7.4): root for the etc module, from the effective uid.
	//
	pub owner: TreeOwner,
}



impl Target
{
	/// Build a target from the trigger's arguments. Empty values mean: not set in gitolite.
	//
	pub fn from_args( args: &crate::RepoArgs, config: &ServerConfig ) -> Result<Self>
	{
		transport::check_repo_name( &args.repo )?;

		let git_dir = match args.git_dir.as_str()
		{
			"" => config.git_dirs.join( format!("{}.git", args.repo) ) ,
			p  => PathBuf::from(p)                                     ,
		};

		// Without GTF_BRANCH: the instance's default branch (Q66).
		//
		let branch = match args.branch.as_str()
		{
			"" => config.branch.clone() ,
			b  => b.to_string()         ,
		};

		let target = Self
		{
			name          : args.repo.clone()                                              ,
			tree          : args.tree.clone()                                              ,
			runtime_group : Some( args.runtime_group.clone() ).filter( |g| !g.is_empty() ) ,
			remove_dot_git: args.remove_dot_git                                            ,
			remote_url    : transport::url( &args.repo )                                   ,
			lock          : config.git_dirs.join( format!("{}.lock", args.repo) )          ,
			lock_timeout  : std::time::Duration::from_secs( config.lock_timeout )          ,
			claims        : config.git_dirs.join( "claims" )                               ,
			owner         : TreeOwner::of_process()                                        ,
			git_dir ,
			branch  ,
		};

		target.check()?;

		Ok( target )
	}



	/// Paths must be absolute: gitofish runs from `/`, and a relative path in gitolite.conf is a mistake.
	//
	pub fn check( &self ) -> Result<()>
	{
		if    !self.tree.is_absolute()
		   || !self.git_dir.is_absolute()
		   || !self.lock.is_absolute()
		{
			bail!( "repo '{}': GTF_TREE, GTF_GITDIR and git_dirs must be absolute paths", self.name );
		}


		if git2::Reference::is_valid_name( &self.branch_ref() ) { Ok(()) }

		else
		{
			bail!( "repo '{}': '{}' is not a valid branch name", self.name, self.branch )
		}
	}



	/// The id of the runtime group, `None` without one (a tree owned by root).
	//
	pub fn runtime_gid( &self ) -> Result< Option<u32> >
	{
		let Some( name ) = self.runtime_group.as_deref()

		else
		{
			return Ok( None );
		};


		let group = nix::unistd::Group::from_name( name )?

			.ok_or_else( || anyhow!( "the runtime group '{name}' of '{}' does not exist", self.name ) )?;


		Ok(Some( group.gid.as_raw() ))
	}



	/// The full name of the deploy branch: `refs/heads/<branch>`.
	//
	pub fn branch_ref( &self ) -> String
	{
		format!( "refs/heads/{}", self.branch )
	}



	/// Open the tree's repository, through its git dir.
	//
	pub fn open( &self ) -> Result<Repository>
	{
		// The git dir exists, so the tree was deployed before. A missing tree needs an admin (spec E1,
		// Q28): never sync it as "every file deleted".
		//
		if !self.tree.is_dir()
		{
			bail!
			(
				"the tree {} of '{}' is missing, but it was deployed before (its git dir exists): restore \
				 it, or remove {} to deploy it afresh",
				self.tree.display(),
				self.name,
				self.git_dir.display(),
			);
		}


		let repo =

			Repository::open( &self.git_dir ).with_context( || format!( "opening {}", self.git_dir.display() ) )?;


		hardening::check( &repo, &self.name, Some(&self.tree) )?;

		Ok( repo )
	}
}
