//! LOCK (spec §2.1 P7, §2.4): operations on one repo never run at the same time.
//!
//! The lock spans a whole gitolite operation: PRE_GIT takes it, the deploy hook checks it, POST_GIT
//! releases it. Those are separate processes, so a lock held by a process (like `flock`) can't span
//! them. Instead the lock file records its holder: the gitolite transaction, `GL_TID`, which is the
//! pid of the `gitolite-shell` process that runs the operation and stays alive until after POST_GIT.
//!
//! - **Stale locks:** a holder whose process is gone (gitolite was killed, or a trigger failed and
//!   POST_GIT never ran) doesn't hold the lock any more. Its process start time is recorded too, so
//!   that a new process that happens to get the same pid isn't taken for the holder.
//! - **Atomic changes:** reading and changing the lock file happens under `flock` on that file, so two
//!   waiters can't both find it free or stale and both take it.
//! - **Waiting** has a limit (spec §6.4): then the operation fails, naming the holder and how long it has
//!   held the lock. The developer is told once that the operation waits.
//! - **`/proc` must show other users' processes:** the holder is the hosting user's gitolite-shell. With
//!   `hidepid`, every holder would look dead and the lock would exclude nobody. This fails closed: an
//!   operation starts by looking up its own transaction ([`Holder::of_transaction`]), which then fails
//!   too, so every operation is refused rather than run without the lock.
//! - **The file owner's own operations** (its fetches and pushes through gitolite) take no lock: the
//!   triggers skip them (loop avoidance), and they run inside an operation that holds it.
//
use crate::import :: * ;
use nix::fcntl    :: { Flock, FlockArg                                                                            } ;
use std           :: { io::{ Read as _, Seek as _, Write as _ }, os::unix::fs::OpenOptionsExt as _, thread::sleep } ;
use std::time     :: { Duration, Instant, SystemTime                                                              } ;


/// How often a waiter looks at the lock again.
//
pub const POLL: Duration = Duration::from_millis(200);


/// The holder of a lock: a gitolite transaction, identified by the pid and start time of its process.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub struct Holder
{
	/// `GL_TID`: the pid of the gitolite-shell process of the operation.
	//
	pub pid: u32,

	/// When that process started, in clock ticks since boot (`/proc/<pid>/stat`, field 22).
	//
	pub start: u64,
}



impl Holder
{
	/// The holder for a gitolite transaction, whose process must be running.
	//
	pub fn of_transaction( transaction: &str ) -> Result<Self>
	{
		let pid = transaction

			.parse()
			.with_context( || format!( "the gitolite transaction '{transaction}' is not a process id" ) )?;


		let start = start_time(pid)?.ok_or_else( || anyhow!( "the gitolite transaction {pid} is not running" ) )?;

		Ok( Self { pid, start } )
	}


	/// Whether the holder's process still runs: same pid, same start time.
	//
	pub fn is_alive( &self ) -> bool
	{
		matches!( start_time( self.pid ), Ok( Some(start) ) if start == self.start )
	}


	fn parse( text: &str ) -> Option<Self>
	{
		let (pid, start) = text.trim().split_once(' ')?;

		Some( Self
		{
			pid  : pid   .parse().ok()? ,
			start: start .parse().ok()? ,
		})
	}


	fn format( &self ) -> String
	{
		format!( "{} {}\n", self.pid, self.start )
	}
}



/// The start time of a process, `None` when it doesn't exist.
///
/// Field 22 of `/proc/<pid>/stat`. The second field, the command name in parentheses, may contain
/// spaces and parentheses itself: count from the last `)`.
//
fn start_time( pid: u32 ) -> Result< Option<u64> >
{
	let stat = match fs::read_to_string( format!("/proc/{pid}/stat") )
	{
		Ok( stat ) => stat                                                     ,
		Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok( None )     ,
		Err(e) => return Err(e).context( format!("reading /proc/{pid}/stat") ) ,
	};

	let after_name = stat.rsplit_once(')').map( |(_, rest)| rest ).unwrap_or_default();


	// After the name come fields 3, 4, …: field 22 is the 20th.
	//
	let start = after_name

		.split_whitespace()
		.nth(19)
		.and_then( |field| field.parse().ok() )
		.ok_or_else( || anyhow!( "unexpected contents of /proc/{pid}/stat" ) )?;


	Ok(Some( start ))
}



/// The lock file of a repo, under `flock` while it is read or changed.
//
struct LockFile
{
	file: Flock<fs::File>,
}



impl LockFile
{
	/// Open (create) and `flock` the lock file. Waits for another process that is reading or changing
	/// it, which takes no time.
	//
	fn open( path: &Path ) -> Result<Self>
	{
		let file = fs::OpenOptions::new()

			.read        ( true  )
			.write       ( true  )
			.create      ( true  )
			.truncate    ( false )
			.mode        ( 0o600 )
			.open        ( path  )
			.with_context( || format!( "opening the lock file {}", path.display() ) )?;


		let file = Flock::lock( file, FlockArg::LockExclusive )

			.map_err( |(_, e)| e )
			.with_context( || format!( "flock {}", path.display() ) )?;


		Ok( Self { file } )
	}



	/// The recorded holder, if any. A file that doesn't parse counts as free: it can only be left by a
	/// write that was interrupted, and its writer is gone.
	//
	fn holder( &mut self ) -> Result< Option<Holder> >
	{
		let mut text = String::new();

		self.file.rewind()?;
		self.file.read_to_string( &mut text )?;

		Ok( Holder::parse(&text) )
	}


	/// How long the current holder has held the lock: since the file was last written.
	//
	fn held_for( &self ) -> Duration
	{
		self

			.file
			.metadata()
			.and_then( |m| m.modified() )
			.ok()
			.and_then( |t| SystemTime::now().duration_since(t).ok() )
			.unwrap_or_default()
	}



	fn set( &mut self, holder: Option<Holder> ) -> Result<()>
	{
		self.file.set_len(0)?;
		self.file.rewind()?;


		if let Some( holder ) = holder
		{
			self.file.write_all( holder.format().as_bytes() )?;
		}


		self.file.sync_data()?;

		Ok(())
	}
}



/// Take the lock for `holder`, waiting while another live transaction holds it, at most `limit`.
///
/// `waiting` is called once, with the holder, if the lock is busy: to tell the developer.
/// Taking a lock the same transaction holds already succeeds.
//
pub fn acquire( path: &Path, holder: Holder, limit: Duration, mut waiting: impl FnMut(Holder) ) -> Result<()>
{
	let mut told = false;
	let start    = Instant::now();

	loop
	{
		let mut lock = LockFile::open( path )?;


		match lock.holder()?
		{
			Some( other ) if other != holder && other.is_alive() =>
			{
				if start.elapsed() >= limit
				{
					bail!
					(
						"{} is busy: transaction {} has held it for {}, giving up after {}" ,
						path.display()                                                      ,
						other.pid                                                           ,
						minutes( lock.held_for() )                                          ,
						minutes( limit           )                                          ,
					);
				}


				if !told
				{
					waiting( other );
					told = true;
				}
			}

			stale_or_free =>
			{
				if let Some( stale ) = stale_or_free.filter( |h| *h != holder )
				{
					warn!( "{}: taking over the stale lock of transaction {}", path.display(), stale.pid );
				}


				lock.set( Some(holder) )?;

				debug!( "{}: locked by transaction {}", path.display(), holder.pid );

				return Ok(());
			}
		}


		// Release the flock while waiting, so the holder can release the lock.
		//
		drop( lock );
		sleep( POLL );
	}
}



/// Take the lock for `holder` if no other live transaction holds it, without waiting: `false` when one
/// does. For the periodic check (spec §9.2), which skips a repo an operation works on.
//
pub fn try_acquire( path: &Path, holder: Holder ) -> Result<bool>
{
	let mut lock = LockFile::open( path )?;

	match lock.holder()?
	{
		Some( other ) if other != holder && other.is_alive() => Ok( false ),

		stale_or_free =>
		{
			if let Some( stale ) = stale_or_free.filter( |h| *h != holder )
			{
				warn!( "{}: taking over the stale lock of transaction {}", path.display(), stale.pid );
			}


			lock.set( Some(holder) )?;

			Ok( true )
		}
	}
}



/// The live holder of the lock and how long it has held it, if it has held it longer than `limit`: an
/// operation that hangs (spec §6.5).
//
pub fn held_longer( path: &Path, limit: Duration ) -> Result< Option<(Holder, Duration)> >
{
	let mut lock = LockFile::open( path )?;

	Ok( lock.holder()?.filter(Holder::is_alive).map(|h| ( h, lock.held_for() )).filter(|(_, d)| *d > limit) )
}


/// A duration for messages, in whole minutes or seconds.
//
pub fn minutes( duration: Duration ) -> String
{
	match duration.as_secs()
	{
		s if s >= 120 => format!( "{} minutes" , s / 60 ) ,
		s             => format!( "{s} seconds"         ) ,
	}
}



/// Release the lock, if `holder` holds it. A lock held by someone else is left alone: this
/// transaction lost it (it was taken over as stale), and the new holder must keep it.
//
pub fn release( path: &Path, holder: Holder ) -> Result<()>
{
	let mut lock = LockFile::open( path )?;


	match lock.holder()?
	{
		Some(h) if h == holder =>
		{
			lock.set( None )?;
			debug!( "{}: released by transaction {}", path.display(), holder.pid );
		}

		other => warn!( "{}: not releasing, held by {other:?}, not by transaction {}", path.display(), holder.pid )
	}


	Ok(())
}



/// Whether `holder` holds the lock.
//
pub fn held_by( path: &Path, holder: Holder ) -> Result<bool>
{
	Ok( LockFile::open( path )?.holder()? == Some( holder ) )
}


/// Fail unless `holder` holds the lock: the deploy step only runs inside an operation that took it.
//
pub fn check( path: &Path, holder: Holder ) -> Result<()>
{
	let mut lock = LockFile::open( path )?;

	match lock.holder()?
	{
		Some(h) if h == holder => Ok(()),
		other                  => bail!( "the repo lock is not held by this operation ({other:?}): refusing to deploy" )
	}
}
