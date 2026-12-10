//! gitofish's own git transport: the file owner's only way to the bare repos (spec §2.4, §5.4).
//!
//! The bare repos belong to the hosting user and are private to it. The file owner reaches them the
//! way a developer does, through gitolite, so that gitolite checks and logs every fetch and push the
//! file owner makes. A developer comes in through sshd, which runs `gitolite-shell <name>`; the file
//! owner has no SSH key (T6). Instead, for each connection, this transport runs the remote wrapper,
//! which runs `gitolite-shell <file owner>` as the hosting user through sudo. The git protocol (v0,
//! libgit2 has no v2) then goes over the wrapper's stdin and stdout.
//!
//! The alternatives were rejected:
//!
//! - a path to the bare repo: libgit2 would write to it directly. No hooks run, so gitolite's access
//!   rules and log are bypassed, and the file owner would need write access to all of gitolite's repos;
//! - libssh2 with a key: a key that can be stolen and an sshd login for a user that never logs in,
//!   and OpenSSL and libssh2 in the static build.
//!
//! URLs have the form `gitofish://gitolite/<repo>`. The host part is ignored: there is one gitolite.
//! It is there so that relative submodule URLs (`../css`) resolve to `gitofish://gitolite/css`.
//
use crate::import :: * ;
use git2          :: { transport::{ Service, SmartSubtransport, SmartSubtransportStream, Transport }, Error } ;
use std           :: { io::{ Read, Write }, process::{ Child, Command, Stdio }, sync::OnceLock              } ;
use std           :: { os::fd::{ AsFd, BorrowedFd }, time::Duration                                         } ;
use nix::poll     :: { poll, PollFd, PollFlags, PollTimeout                                                 } ;


/// A connection that sends nothing for this long, in either direction, fails (spec §6.4): the wrapper
/// is killed. A limit on silence, not on the whole transfer: a large first fetch may take long.
//
pub const SILENCE: Duration = Duration::from_secs(120);


/// The URL scheme of the transport.
//
pub const SCHEME: &str = "gitofish";


const PREFIX: &str = "gitofish://gitolite/";


/// The URL of a gitolite repo for this transport.
//
pub fn url( repo: &str ) -> String
{
	format!( "{PREFIX}{repo}" )
}


/// Repo names gitofish accepts: no slashes (one level of repos for now, like the installer), nothing
/// that could start an option, and no quote: the name ends up in single quotes in the command that
/// gitolite-shell parses.
//
pub fn check_repo_name( repo: &str ) -> Result<()>
{
	let mut chars = repo.chars();

	let valid =    chars.next().is_some_and( |c| c.is_ascii_alphanumeric() )
	            && chars.all( |c| c.is_ascii_alphanumeric() || "._-".contains(c) )
	            && repo.len() <= 100;

	if valid { Ok(()) }

	else { bail!( "'{repo}' is not a valid repo name" ) }
}


/// The remote wrapper, set once by [`register`].
//
static WRAPPER: OnceLock<PathBuf> = OnceLock::new();


/// Register the transport for `gitofish://` URLs, running `wrapper` for each connection.
///
/// Call once, at the start of `main`, before any remote is used.
///
/// # Why this needs `unsafe`
///
/// One of the two `unsafe` blocks of gitofish (see CONTRIBUTING.md, "Unsafe code").
///
/// libgit2 keeps its custom transports in a global list of its C code, shared by the whole process,
/// without a lock: `git_transport_register` adds to it, and every fetch or push looks a URL up in it.
/// Adding while another thread looks up is a data race: undefined behaviour, which Rust can't rule out
/// across the C boundary. So git2 marks [`git2::transport::register`] `unsafe`: the caller promises that
/// no other thread uses a remote meanwhile.
///
/// The promise holds:
/// - `main` calls this right after [`crate::isolate_from_git_config`], before it uses a remote and
///   before it starts a thread.
/// - The tests call it once per test binary, in the `OnceLock` of `served()` in `tests/common`, before
///   any test uses a remote.
///
/// There is no safe way to the same result. The transport is how gitofish reaches the gitolite repos:
/// they belong to the hosting user, so a fetch or push runs the remote wrapper (sudo to the hosting user,
/// then gitolite-shell) and speaks git's protocol through its stdin and stdout (spec §91 X-12). libgit2
/// knows no such URL of its own (it has no `ext::` transport), and a transport can only be given to it
/// through this registry. The other way would be the git command line for every fetch and push, instead
/// of libgit2.
//
pub fn register( wrapper: PathBuf ) -> Result<()>
{
	if WRAPPER.set( wrapper ).is_err() { bail!( "the gitofish transport is registered already" ); }

	// SAFETY: no other thread uses a remote meanwhile: see "Why this needs `unsafe`" above.
	//
	#[ allow( unsafe_code ) ]
	//
	unsafe {
		git2::transport::register( SCHEME, |remote| Transport::smart( remote, false, Gitolite ) )

	}.context( "registering the gitofish transport" )
}


/// The subtransport. `rpc = false` (stateful, like ssh): libgit2 reuses the stream of the `…Ls` step
/// for the actual upload or receive (§91 X-12), so one wrapper process serves one connection.
//
struct Gitolite;


impl SmartSubtransport for Gitolite
{
	fn action( &self, url: &str, action: Service ) -> Result< Box<dyn SmartSubtransportStream>, Error >
	{
		let repo = url

			.strip_prefix( PREFIX )
			.ok_or_else( || Error::from_str( &format!("gitofish transport: unsupported url '{url}'") ) )?;


		check_repo_name( repo ).map_err( |e| Error::from_str( &e.to_string() ) )?;


		let verb = match action
		{
			Service::UploadPackLs  |
			Service::UploadPack   => "git-upload-pack",

			Service::ReceivePackLs  |
			Service::ReceivePack   => "git-receive-pack"
		};


		let wrapper = WRAPPER.get().ok_or_else( || Error::from_str( "gitofish transport: not registered" ) )?;

		debug!( "transport: {verb} '{repo}' through {}", wrapper.display() );


		// The wrapper is called like ssh: `<host> <command>`. stderr is inherited: gitolite's own
		// messages (e.g. an access denial) reach the log and, inside a developer's push, the developer.
		//
		let child = Command::new( wrapper )

			.arg    ( "gitolite"                 )
			.arg    ( format!("{verb} '{repo}'") )
			.stdin  ( Stdio::piped()             )
			.stdout ( Stdio::piped()             )
			.stderr ( Stdio::inherit()           )
			.spawn  ()
			.map_err( |e| Error::from_str( &format!("gitofish transport: running {}: {e}", wrapper.display()) ) )?;


		Ok( Box::new(Connection { child }) )
	}



	fn close( &self ) -> Result<(), Error>
	{
		Ok(())
	}
}



/// One connection: the wrapper process and its pipes.
//
struct Connection
{
	child: Child,
}



/// Wait until `fd` is ready, at most [`SILENCE`]: `false` when it isn't.
//
fn ready( fd: BorrowedFd<'_>, flags: PollFlags ) -> io::Result<bool>
{
	let mut fds = [PollFd::new( fd, flags )];
	let timeout = PollTimeout::try_from( SILENCE ).unwrap_or( PollTimeout::MAX );

	loop
	{
		match poll( &mut fds, timeout )
		{
			Ok(0) => return Ok( false )                 ,
			Ok(_) => return Ok( true  )                 ,
			Err( nix::errno::Errno::EINTR ) => continue ,
			Err(e) => return Err( e.into() )            ,
		}
	}
}



impl Connection
{
	/// Gitolite was silent too long: kill the wrapper, and fail.
	//
	fn silent( &mut self ) -> io::Error
	{
		let _ = self.child.kill();

		io::Error::new( io::ErrorKind::TimedOut, format!("gitolite sent nothing for {} seconds", SILENCE.as_secs()) )
	}
}



impl Read for Connection
{
	fn read( &mut self, buf: &mut [u8] ) -> io::Result<usize>
	{
		let stdout = self.child.stdout.as_mut().ok_or_else( || io::Error::other( "stdout closed" ) )?;


		if ready( stdout.as_fd(), PollFlags::POLLIN )?
		{
			return stdout.read(buf);
		}


		Err( self.silent() )
	}
}



impl Write for Connection
{
	fn write( &mut self, buf: &[u8] ) -> io::Result<usize>
	{
		let stdin = self.child.stdin.as_mut().ok_or_else( || io::Error::other( "stdin closed" ) )?;


		if ready( stdin.as_fd(), PollFlags::POLLOUT )?
		{
			return stdin.write(buf);
		}


		Err( self.silent() )
	}


	fn flush( &mut self ) -> io::Result<()>
	{
		self.child.stdin.as_mut().ok_or_else( || io::Error::other( "stdin closed" ) )?.flush()
	}
}



/// Close stdin, so the server side sees the end of the conversation, and reap the process.
//
impl Drop for Connection
{
	fn drop( &mut self )
	{
		drop( self.child.stdin.take() );

		match self.child.wait()
		{
			Ok( status ) if !status.success() => debug!( "transport: the remote wrapper exited with {status}" ) ,
			Err(e) => warn!( "transport: waiting for the remote wrapper: {e}" )                                 ,
			_      => {}
		}
	}
}
