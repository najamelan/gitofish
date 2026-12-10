//! The server configuration: what gitofish needs to know and gitolite does not tell it.
//!
//! Written by the installer to `/etc/gitofish/gitofish.yml` (spec §3.3 step 8). Readable by the file
//! owner only (`root:gitofish 0640`). Everything about a single repo comes from gitolite instead, as
//! arguments of the trigger (see [`crate::RepoArgs`]).
//
use crate::import::*;


/// The default location, as written by the installer.
//
pub const DEFAULT_PATH: &str = "/etc/gitofish/gitofish.yml";


/// Present while the installer upgrades the server (spec §3.6): the triggers refuse new operations, and
/// the apt hooks record nothing.
//
pub const MAINTENANCE: &str = "/run/gitofish-maintenance";


/// The server configuration.
///
/// Unknown keys are an error: a typo in a key would otherwise silently fall back to a default.
//
#[ derive( Debug, Clone, Deserialize ) ]
#[ serde( deny_unknown_fields ) ]
//
pub struct ServerConfig
{
	/// Where gitolite is installed.
	//
	pub gitolite_dir: PathBuf,

	/// Where the gitofish binary and its helpers are installed.
	//
	pub gitofish_dir: PathBuf,

	/// The remote wrapper, if not `<gitofish_dir>/remote`: the etc instance has its own (spec §7.2).
	//
	#[ serde( default ) ]
	//
	pub remote: Option<PathBuf>,

	/// The user that runs this gitolite instance.
	//
	pub hosting_user: String,

	/// The user gitofish runs as, and its fixed gitolite user name.
	//
	pub file_owner: String,

	/// The default parent of the git dirs, for repos without `GTF_GITDIR`: `<git_dirs>/<repo>.git`.
	//
	pub git_dirs: PathBuf,

	/// The deploy branch of repos without `GTF_BRANCH` (Q66). Default: `deploy`.
	//
	#[ serde( default = "default_branch" ) ]
	//
	pub branch: String,

	/// The author and committer of server commits (spec §2.2 SYNC).
	//
	pub identity: Identity,

	/// The command that tells someone about server changes (spec §9.3). Opt in: without it, the journal
	/// only.
	//
	#[ serde( default ) ]
	//
	pub notify: Option<Notify>,

	/// Seconds an operation waits for the repo lock before it gives up (spec §6.4). Default: 600.
	//
	#[ serde( default = "default_lock_timeout" ) ]
	//
	pub lock_timeout: u64,
}



fn default_lock_timeout() -> u64
{
	600
}


/// The notify command of the periodic check (spec §9.3).
//
#[ derive( Debug, Clone, Deserialize ) ]
#[ serde( deny_unknown_fields ) ]
//
pub struct Notify
{
	/// The program and its arguments, no shell. `{subject}`, `{repo}` and `{host}` are replaced.
	//
	pub run: Vec<String>,

	/// Seconds before it is killed. Default: 30.
	//
	#[ serde( default = "default_notify_timeout" ) ]
	//
	pub timeout: u64,
}


fn default_notify_timeout() -> u64
{
	30
}


/// The author and committer of the commits gitofish makes.
//
#[ derive( Debug, Clone, Deserialize ) ]
#[ serde( deny_unknown_fields ) ]
//
pub struct Identity
{
	/// Name of the author and committer.
	//
	pub name: String,

	/// Email of the author and committer.
	//
	pub email: String,
}


fn default_branch() -> String
{
	"deploy".into()
}



impl ServerConfig
{
	/// Read and parse the configuration file.
	//
	pub fn load( path: &Path ) -> Result<Self>
	{
		let text = fs::read_to_string( path ).with_context( || format!( "reading {}", path.display() ) )?;

		serde_norway::from_str( &text ).with_context( || format!( "parsing {}", path.display() ) )
	}


	/// The remote wrapper that gitofish's transport runs for every connection to gitolite.
	//
	pub fn remote_wrapper( &self ) -> PathBuf
	{
		self.remote.clone().unwrap_or_else( || self.gitofish_dir.join( "remote" ) )
	}
}
