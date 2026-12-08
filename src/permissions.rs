//! FIX-PERMISSIONS (spec §2.2, §5.3 T10): restore ownership and modes that git does not track.
//!
//! gitofish knows nothing about permissions itself. The admin may put a root-owned script at
//! `/etc/gitofish/permissions/<repo>`. gitofish runs it as root through sudo, after every change to the
//! tree: a deploy, the restore after a failed deploy. The script is responsible for everything the
//! tree's defaults (spec §5.3 T3) don't cover, like upload directories that the runtime user may write
//! to.
//!
//! - No script: nothing to do. With T3's defaults it is often not needed at all.
//! - No arguments, the environment cleared: the sudoers rule allows exactly `<script> ""`, and the
//!   script knows which tree it is for.
//! - `sudo -n`: never wait for a password, fail instead (P6).
//! - Its output goes to stderr, which reaches the developer's push output. Never to stdout: in a
//!   gitolite trigger, stdout is the git protocol stream.
//! - A script that fails fails the deploy, and the tree is restored to `old` (P8).
//
use crate::import :: *                  ;
use std::process  :: { Command, Stdio } ;


/// sudo, by absolute path: never found through `PATH` (P5).
//
const SUDO: &str = "/usr/bin/sudo";


/// The `PATH` the script runs with: the environment is cleared.
//
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";


/// A permission script and how to run it.
//
#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
pub struct PermissionScript
{
	/// The script. It may not exist.
	//
	pub path: PathBuf,

	/// Run it through `sudo -n`, as on the server. The tests run it directly.
	//
	pub sudo: bool,
}



impl PermissionScript
{
	/// A script run through sudo, as on the server.
	//
	pub fn sudo( path: PathBuf ) -> Self
	{
		Self { path, sudo: true }
	}



	/// Run the script if it exists.
	//
	pub fn run( &self ) -> Result<()>
	{
		match fs::symlink_metadata( &self.path )
		{
			Ok(_) => {}

			Err(e) if e.kind() == io::ErrorKind::NotFound =>
			{
				debug!( "no permission script {}", self.path.display() );
				return Ok(());
			}

			Err(e) => return Err(e).context( format!( "reading {}", self.path.display() ) )
		}


		let mut command = match self.sudo
		{
			true =>
			{
				let mut c = Command::new( SUDO );
				c.arg( "-n" ).arg( &self.path );
				c
			}

			false => Command::new( &self.path )
		};


		let status = command

			.env_clear()
			.env        ( "PATH"       , PATH )
			.current_dir( "/"                 )
			.stdin      ( Stdio::null()       )
			.stdout     ( io::stderr()        )
			.status()
			.with_context( || format!( "running the permission script {}", self.path.display() ) )?;


		if !status.success() { bail!( "the permission script {} failed: {status}", self.path.display() ); }

		info!( "ran the permission script {}", self.path.display() );

		Ok(())
	}
}
