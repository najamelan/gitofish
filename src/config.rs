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

	/// Where the gitofish binary and its helpers are installed. The remote wrapper is `<gitofish_dir>/remote`.
	//
	pub gitofish_dir: PathBuf,

	/// The user that runs this gitolite instance.
	//
	pub hosting_user: String,

	/// The user gitofish runs as, and its fixed gitolite user name.
	//
	pub file_owner: String,

	/// The default parent of the git dirs, for repos without `GTF_GITDIR`: `<git_dirs>/<repo>.git`.
	//
	pub git_dirs: PathBuf,

	/// Where the admin puts the permission scripts, `<permissions_dir>/<repo>` (spec §5.3 T10). The
	/// sudoers file allows exactly these paths.
	//
	#[ serde( default = "default_permissions_dir" ) ]
	//
	pub permissions_dir: PathBuf,

	/// The author and committer of server commits (spec §2.2 SYNC).
	//
	pub identity: Identity,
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


fn default_permissions_dir() -> PathBuf
{
	PathBuf::from( "/etc/gitofish/permissions" )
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
		self.gitofish_dir.join( "remote" )
	}
}
