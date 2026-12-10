//! Telling the admin (spec §6.5). Operations write down the failures that need an admin; only the
//! periodic check notifies (§9.3), once per failure, and once more when it is gone.
//!
//! - `<git_dirs>/<repo>.failed`: the last such failure, removed by the next operation that succeeds;
//! - `<git_dirs>/<repo>.unrun`: the actions of deploys that landed but never ran them (E37), until
//!   notified;
//! - `<git_dirs>/<repo>.failure-notified`: the failure the watch notified last.
//!
//! Writing them never fails an operation: they are reports, and the journal has everything anyway.
//
use crate   :: { import::*, record, Target } ;
use std::io :: Write as _                    ;


fn failed_file  ( target: &Target ) -> PathBuf { target.lock.with_extension( "failed"           ) }
fn unrun_file   ( target: &Target ) -> PathBuf { target.lock.with_extension( "unrun"            ) }
fn notified_file( target: &Target ) -> PathBuf { target.lock.with_extension( "failure-notified" ) }


/// An operation failed in a way that needs an admin.
//
pub fn record( target: &Target, error: &anyhow::Error )
{
	let file = failed_file( target );

	if let Err(e) = record::write_atomic( &file, &format!("{error:#}\n") )
	{
		warn!( "{}: writing {}: {e}", target.name, file.display() );
	}
}


/// An operation succeeded: whatever failed before works again.
//
pub fn clear( target: &Target )
{
	let file = failed_file( target );

	if let Err(e) = fs::remove_file( &file )
		&& e.kind() != io::ErrorKind::NotFound
	{
		warn!( "{}: removing {}: {e}", target.name, file.display() );
	}
}


/// The failure an operation recorded, if any.
//
pub fn recorded( target: &Target ) -> Option<String>
{
	fs::read_to_string( failed_file(target) ).ok().map( |text| text.trim_end().to_string() )
}



/// Actions that never ran (E37): appended, one line each, until the watch notifies them.
//
pub fn unrun( target: &Target, message: &str )
{
	let file = unrun_file( target );


	let appended = fs::OpenOptions::new()

		.create  (  true )
		.append  (  true )
		.open    ( &file )
		.and_then( |mut out| writeln!( out, "{message}" ) );


	if let Err(e) = appended
	{
		warn!( "{}: writing {}: {e}", target.name, file.display() );
	}
}



/// The actions that never ran, if any were written down.
//
pub fn unrun_pending( target: &Target ) -> Option<String>
{
	fs::read_to_string( unrun_file(target) ).ok().filter( |text| !text.trim().is_empty() )
}


/// The watch notified the actions that never ran.
//
pub fn unrun_notified( target: &Target ) -> Result<()>
{
	let file = unrun_file( target );

	fs::remove_file( &file ).with_context( || format!( "removing {}", file.display() ) )
}


/// The failure the watch notified last.
//
pub fn notified( target: &Target ) -> Option<String>
{
	fs::read_to_string( notified_file(target) ).ok()
}



/// Remember the failure the watch notified, or that it notified that it was gone (`None`).
//
pub fn set_notified( target: &Target, failure: Option<&str> ) -> Result<()>
{
	let file = notified_file( target );


	let done = match failure
	{
		Some( text ) => record::write_atomic( &file, text ),

		None => match fs::remove_file( &file )
		{
			Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()) ,
			other => other                                          ,
		}
	};


	done.with_context( || format!( "writing {}", file.display() ) )
}
