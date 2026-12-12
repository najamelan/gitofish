//! Lists SYNC reports when something is new in them, and the watch notifies (spec §2.2, §9.3): the ignored
//! files of a tree (step 4), and the tracked files the file owner doesn't own (step 1).
//!
//! - `<git_dirs>/<repo>.<name>`: the list the last SYNC found, one entry per line;
//! - `<git_dirs>/<repo>.<name>-notified`: the list the watch notified last.
//
use crate::{ import::*, record, Target };


/// At most this many entries in a report, then a count.
//
const SHOWN: usize = 50;


/// One of the lists.
//
#[ derive( Debug, Clone, Copy ) ]
//
pub struct Report
{
	/// The extension of its files.
	//
	pub name: &'static str,

	/// What SYNC tells, after `gitofish: <repo>: `.
	//
	pub told: &'static str,

	/// The subject of the notification, around the repo and the host: `gitofish: <noticed> <repo> on <host>`.
	//
	pub noticed: &'static str,
}


/// Ignored files (SYNC step 4).
//
pub const IGNORED: Report = Report
{
	name   : "ignored"                                                 ,
	told   : "ignored files appeared in the tree, not recorded by git" ,
	noticed: "ignored files appeared in"                               ,
};


/// Tracked files the file owner doesn't own (SYNC step 1), each with its owner.
//
pub const OWNERS: Report = Report
{
	name   : "owners"                                   ,
	told   : "tracked files the file owner doesn't own" ,
	noticed: "files not owned by the file owner in"     ,
};



impl Report
{
	/// `<git_dirs>/<repo>.<name>`: the list the last SYNC found.
	//
	pub fn seen_file( &self, target: &Target ) -> PathBuf
	{
		target.lock.with_extension( self.name )
	}


	/// `<git_dirs>/<repo>.<name>-notified`: the list the watch notified last.
	//
	pub fn notified_file( &self, target: &Target ) -> PathBuf
	{
		target.lock.with_extension( format!("{}-notified", self.name) )
	}



	/// Write down the list SYNC found, and tell whoever's operation this is, and the journal, about the
	/// entries that weren't in it at the last SYNC. Never fails the operation: a failure is a warning.
	//
	pub(crate) fn tell_new( &self, target: &Target, now: Result< Vec<String> > )
	{
		let new = now.and_then( |now|
		{
			let file   = self.seen_file( target );
			let before = read_list( &file )?.unwrap_or_default();

			write_list( &file, &now )?;

			Ok( now
				.into_iter()
				.filter(|e| !before.contains(e))
				.collect::<Vec<String>>())
		});


		match new
		{
			Ok(new) if new.is_empty() => {}

			Ok(new) =>
			{
				let text = listing( &new );

				say!( "gitofish: {}: {}:\n{text}", target.name, self.told );
				warn!( "{}: {}:\n{text}", target.name, self.told );
			}

			Err(e) => warn!( "{}: {}: {e:#}", target.name, self.name )
		}
	}



	/// Without a notified list, start from what the last SYNC found, before the watch's own SYNC: what it
	/// finds is news (spec §9.3). Without any list, from none.
	//
	pub(crate) fn start_notified( &self, target: &Target ) -> Result<()>
	{
		let file = self.notified_file( target );


		if read_list( &file )?.is_some()
		{
			return Ok(());
		}


		let seen = read_list( &self.seen_file(target) )?.unwrap_or_default();

		write_list( &file, &seen )
	}



	/// The entries the watch hasn't notified yet, `None` when there is nothing to tell; then `notified`
	/// with them, once they are sent.
	//
	pub(crate) fn unnotified( &self, target: &Target ) -> Result< Option<(Vec<String>, Vec<String>)> >
	{
		let Some(now) = read_list( &self.seen_file(target) )?

		else
		{
			return Ok( None );
		};


		// A run that never got to `start_notified` starts from the list as it is.
		//
		let before = read_list( &self.notified_file(target) )?.unwrap_or_else( || now.clone() );
		let new    = now.iter().filter( |e| !before.contains(e) ).cloned().collect();

		Ok(Some( (now, new) ))
	}



	/// The list as notified.
	//
	pub(crate) fn notified( &self, target: &Target, now: &[String] ) -> Result<()>
	{
		write_list( &self.notified_file(target), now )
	}
}



/// The entries for a report: one per line, indented, at most [`SHOWN`], then a count.
//
pub(crate) fn listing( entries: &[String] ) -> String
{
	let mut text: String = entries.iter().take( SHOWN ).map( |e| format!( "  {e}\n" ) ).collect();


	if entries.len() > SHOWN
	{
		text.push_str( &format!("  … and {} more\n", entries.len() - SHOWN) );
	}


	text
}



/// A list file, `None` when there is none.
//
fn read_list( file: &Path ) -> Result<Option< Vec<String> >>
{
	match fs::read_to_string( file )
	{
		Ok( text ) =>
		{
			Ok(Some
			(
				text
					.lines()
					.filter(|l| !l.is_empty())
					.map(String::from)
					.collect()
			))
		}

		Err(e) if e.kind() == io::ErrorKind::NotFound => Ok( None ),

		Err(e) => Err(e).with_context( || format!( "reading {}", file.display() ) )
	}
}



fn write_list( file: &Path, entries: &[String] ) -> Result<()>
{
	let text: String = entries.iter().map( |e| format!( "{e}\n" ) ).collect();

	record::write_atomic( file, &text ).with_context( || format!( "writing {}", file.display() ) )
}
