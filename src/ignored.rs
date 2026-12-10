//! Ignored files (spec §2.2 SYNC step 4, §9.3): files in the tree that `.gitignore` hides from git.
//! gitofish never commits them, but someone may have put a file where git doesn't look: SYNC reports
//! those that are new, the periodic check notifies them.
//!
//! - `<git_dirs>/<repo>.ignored`: the ignored files the last SYNC found, one per line;
//! - `<git_dirs>/<repo>.ignored-notified`: the list the watch notified last.
//!
//! Content module only: only root writes to `/etc`, and its `.gitignore` lists files that appear on their
//! own.
//
use crate::{ import::*, permissions::{ self, Segment, TreeOwner }, record, submodule::Node, Target };


/// At most this many paths in a report, then a count.
//
const SHOWN: usize = 50;


/// `<git_dirs>/<repo>.ignored`: the ignored files the last SYNC found.
//
pub fn seen_file( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "ignored" )
}


/// `<git_dirs>/<repo>.ignored-notified`: the ignored files the watch notified last.
//
pub fn notified_file( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "ignored-notified" )
}



/// SYNC step 4: tell whoever's operation this is, and the journal, about the ignored files that weren't
/// there at the last SYNC. Never fails the operation: a failure is a warning.
//
pub(crate) fn report( target: &Target, nodes: &[Node] )
{
	if matches!( target.owner, TreeOwner::Root { .. } ) { return; }

	match new_since_last( target, nodes )
	{
		Ok(new) if new.is_empty() => {}

		Ok(new) =>
		{
			let text = listing( &new );

			say!( "gitofish: {}: ignored files appeared in the tree, not recorded by git:\n{text}", target.name );
			warn!( "{}: ignored files appeared in the tree, not recorded by git:\n{text}", target.name );
		}

		Err(e) => warn!( "{}: looking for ignored files: {e:#}", target.name )
	}
}



/// The ignored files now, without those `ignored_quiet` matches, written down for the next SYNC: those
/// that weren't there at the last one.
//
fn new_since_last( target: &Target, nodes: &[Node] ) -> Result< Vec<String> >
{
	let quiet = match nodes.last()
	{
		Some( root ) => quiet( &root.repo, &target.branch_ref() )? ,
		None         => Vec::new()                                 ,
	};


	let now: Vec<String> = scan( nodes )?

		.into_iter()
		.filter( |path| !quiet.iter().any( |q| permissions::matches( q, &components(path) ) ) )
		.collect();


	let before = read_list( &seen_file(target) )?.unwrap_or_default();

	write_list( &seen_file(target), &now )?;

	Ok( now.into_iter().filter(|path| !before.contains( path )).collect() )
}



/// Every ignored file in the tree, inside ignored directories too, in every repo: paths from the root of
/// the tree, sorted.
//
fn scan( nodes: &[Node] ) -> Result< Vec<String> >
{
	let mut options = StatusOptions::new();

	options.include_untracked( false ).include_ignored( true ).recurse_ignored_dirs( true ).exclude_submodules( true );

	let mut paths = Vec::new();


	for node in nodes
	{
		let statuses = node

			.repo
			.statuses( Some(&mut options) )
			.with_context( || format!( "{}: listing ignored files", node.label ) )?;


		for entry in statuses.iter().filter( |e| e.status().is_ignored() )
		{
			// One line per path in the list files: a newline in a name is shown escaped.
			//
			let path = String::from_utf8_lossy( entry.path_bytes() ).replace( '\n', "\\n" );

			paths.push
			(
				if node.path.is_empty() { path }

				else { format!( "{}/{path}", node.path ) }
			);
		}
	}


	paths.sort();
	paths.dedup();

	Ok( paths )
}



/// The `ignored_quiet` patterns of `.gitofish.yml` on the deploy branch: read from the commit, like the
/// permission rules, never from the tree.
//
fn quiet( repo: &Repository, branch_ref: &str ) -> Result<Vec< Vec<Segment> >>
{
	let Ok( reference ) = repo.find_reference( branch_ref )

	else
	{
		return Ok( Vec::new() );
	};


	let commit = reference.peel_to_commit()?.id();

	match permissions::text_of_commit( repo, commit )?
	{
		Some( text ) => permissions::ignored_quiet( &text ) ,
		None         => Ok( Vec::new() )                    ,
	}
}



fn components( path: &str ) -> Vec<String>
{
	path.split('/').map( String::from ).collect()
}


/// The paths for a report: one per line, indented, at most [`SHOWN`], then a count.
//
pub(crate) fn listing( paths: &[String] ) -> String
{
	let mut text: String = paths.iter().take( SHOWN ).map( |p| format!( "  {p}\n" ) ).collect();


	if paths.len() > SHOWN
	{
		text.push_str( &format!("  … and {} more\n", paths.len() - SHOWN) );
	}


	text
}



/// A list file, `None` when there is none.
//
pub(crate) fn read_list( file: &Path ) -> Result<Option< Vec<String> >>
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



pub(crate) fn write_list( file: &Path, paths: &[String] ) -> Result<()>
{
	let text: String = paths.iter().map( |p| format!( "{p}\n" ) ).collect();

	record::write_atomic( file, &text ).with_context( || format!( "writing {}", file.display() ) )
}
