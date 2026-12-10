//! LOCK (spec §2.1 P7, §2.4): waiting, releasing, stale holders.
//!
//! Holders are child processes (`sleep`): a live process with a pid of its own, like the gitolite-shell
//! of a transaction.
//
use
{
	libgitofish::lock :: { self, Holder, POLL                                                                 } ,
	pretty_assertions :: assert_eq                                                                              ,
	std               :: { fs, path::PathBuf, process::{ Child, Command }, sync::mpsc, thread, time::Duration } ,
	tempfile          :: TempDir                                                                                ,
};


/// How long the tests wait for a lock at most.
//
const LIMIT: std::time::Duration = std::time::Duration::from_secs(600);


/// A live process to stand for a transaction. Killed on drop.
//
struct Transaction
{
	child: Child,
}



impl Transaction
{
	fn start() -> Self
	{
		Self { child: Command::new( "sleep" ).arg( "60" ).spawn().expect( "spawn sleep" ) }
	}


	fn holder( &self ) -> Holder
	{
		Holder::of_transaction( &self.child.id().to_string() ).expect( "holder" )
	}


	/// The process ends, as when gitolite is killed: its lock becomes stale.
	//
	fn end( mut self )
	{
		self.child.kill().expect( "kill" );
		self.child.wait().expect( "wait" );
	}
}



impl Drop for Transaction
{
	fn drop( &mut self )
	{
		let _ = self.child.kill();
		let _ = self.child.wait();
	}
}


fn lock_file() -> (TempDir, PathBuf)
{
	let dir  = tempfile::tempdir().expect( "temp dir" );
	let path = dir.path().join( "website.lock" );

	(dir, path)
}


fn never_waits( holder: Holder )
{
	panic!( "must not wait, but the lock is held by {holder:?}" );
}



#[ test ]
//
fn acquire_and_release()
{
	let (_dir, path) = lock_file();
	let t            = Transaction::start();

	lock::acquire( &path, t.holder(), LIMIT, never_waits ).expect( "acquire" );

	assert_eq!( fs::read_to_string(&path).expect("read"), format!("{} {}\n", t.holder().pid, t.holder().start) );
	lock::check( &path, t.holder() ).expect( "held" );

	lock::release( &path, t.holder() ).expect( "release" );

	assert_eq!( fs::read_to_string(&path).expect("read"), "" );
	assert!( lock::check(&path, t.holder()).is_err() );
}



/// The same transaction taking the lock again doesn't wait for itself.
//
#[ test ]
//
fn acquire_twice()
{
	let (_dir, path) = lock_file();
	let t            = Transaction::start();

	lock::acquire( &path, t.holder(), LIMIT, never_waits ).expect( "acquire"       );
	lock::acquire( &path, t.holder(), LIMIT, never_waits ).expect( "acquire again" );
}



/// H9: a second transaction waits until the first releases, and is told once.
//
#[ test ]
//
fn second_transaction_waits()
{
	let (_dir, path) = lock_file();
	let first        = Transaction::start();
	let second       = Transaction::start();

	lock::acquire( &path, first.holder(), LIMIT, never_waits ).expect( "first" );

	let (tx, rx) = mpsc::channel();
	let waiter   = second.holder();
	let path2    = path.clone();


	let handle = thread::spawn( move ||
	{
		let mut told = Vec::new();

		lock::acquire( &path2, waiter, LIMIT, |h| told.push(h) ).expect( "second" );
		tx.send( told ).expect( "send" );
	});


	// Still waiting after a few polls.
	//
	assert!( rx.recv_timeout(POLL * 4).is_err() );

	lock::release( &path, first.holder() ).expect( "release first" );

	let told = rx.recv_timeout( Duration::from_secs(5) ).expect( "the second gets the lock" );

	handle.join().expect( "join" );

	assert_eq!( told, vec![first.holder()] );
	lock::check( &path, second.holder() ).expect( "held by the second" );
}



/// A holder whose process is gone holds nothing: the lock is taken over without waiting.
//
#[ test ]
//
fn stale_lock_is_taken_over()
{
	let (_dir, path) = lock_file();
	let gone         = Transaction::start();
	let next         = Transaction::start();

	lock::acquire( &path, gone.holder(), LIMIT, never_waits ).expect( "first" );
	gone.end();

	lock::acquire( &path, next.holder(), LIMIT, never_waits ).expect( "take over" );
	lock::check( &path, next.holder() ).expect( "held" );
}



/// A recorded pid that now belongs to another process (same pid, other start time) is stale.
//
#[ test ]
//
fn reused_pid_is_stale()
{
	let (_dir, path) = lock_file();
	let t            = Transaction::start();
	let mut old      = t.holder();

	old.start -= 1;

	fs::write( &path, format!("{} {}\n", old.pid, old.start) ).expect( "write" );

	assert!( !old.is_alive() );

	let next = Transaction::start();

	lock::acquire( &path, next.holder(), LIMIT, never_waits ).expect( "take over" );
}



/// A transaction that lost the lock (taken over as stale) must not release the new holder's.
//
#[ test ]
//
fn release_by_another_leaves_the_lock()
{
	let (_dir, path) = lock_file();
	let holder       = Transaction::start();
	let other        = Transaction::start();

	lock::acquire( &path, holder.holder(), LIMIT, never_waits ).expect( "acquire" );
	lock::release( &path, other.holder() ).expect( "release by another" );

	lock::check( &path, holder.holder() ).expect( "still held" );
	assert!( lock::check(&path, other.holder()).is_err() );
}


/// The lock file is private to the file owner.
//
#[ test ]
//
fn lock_file_mode()
{
	use std::os::unix::fs::PermissionsExt;

	let (_dir, path) = lock_file();
	let t            = Transaction::start();

	lock::acquire( &path, t.holder(), LIMIT, never_waits ).expect( "acquire" );

	assert_eq!( fs::metadata( &path ).expect( "metadata" ).permissions().mode() & 0o777, 0o600 );
}


#[ test ]
//
fn transaction_must_be_a_running_process()
{
	assert!( Holder::of_transaction("abc").is_err() );
	assert!( Holder::of_transaction(""   ).is_err() );

	let t   = Transaction::start();
	let pid = t.holder().pid.to_string();

	t.end();

	assert!( Holder::of_transaction(&pid).is_err() );
}



/// A command name with spaces and parentheses doesn't confuse the parsing of `/proc/<pid>/stat`.
//
#[ test ]
//
fn odd_process_names()
{
	let dir = tempfile::tempdir().expect( "temp dir" );
	let odd = dir.path().join( "a b) (c" );

	std::os::unix::fs::symlink( "/usr/bin/sleep", &odd ).expect( "symlink" );

	let mut child = Command::new( &odd ).arg( "60" ).spawn().expect( "spawn" );
	let holder    = Holder::of_transaction( &child.id().to_string() );

	child.kill().expect( "kill" );
	child.wait().expect( "wait" );

	let holder = holder.expect( "holder" );

	assert!( holder.start > 0 );
}



/// The periodic check doesn't wait (spec §9.2): a lock held by a live transaction is left, a free or
/// stale one is taken.
//
#[ test ]
//
fn try_acquire_never_waits()
{
	let (_dir, path) = lock_file();
	let a            = Transaction::start();
	let b            = Transaction::start();

	assert!(  lock::try_acquire(&path, a.holder()).expect("free") );
	assert!( !lock::try_acquire(&path, b.holder()).expect("held") );
	lock::check( &path, a.holder() ).expect( "still a's" );

	a.end();

	assert!( lock::try_acquire(&path, b.holder()).expect("stale") );
	lock::check( &path, b.holder() ).expect( "b's now" );
}



/// Waiting has a limit (spec §6.4): then the operation fails, naming the holder.
//
#[ test ]
//
fn waiting_has_a_limit()
{
	let (_dir, path) = lock_file();
	let first        = Transaction::start();
	let second       = Transaction::start();

	lock::acquire( &path, first.holder(), LIMIT, never_waits ).expect( "first" );

	let start = std::time::Instant::now();
	let e     = lock::acquire( &path, second.holder(), Duration::from_millis(500), |_| {} ).expect_err( "gives up" );

	assert!( start.elapsed() >= Duration::from_millis(500)                                                  );
	assert!( format!("{e:#}").contains(&format!("transaction {} has held it", first.holder().pid)), "{e:#}" );
}
