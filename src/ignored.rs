//! Ignored files (spec §2.2 SYNC step 4, §9.3): files in the tree that `.gitignore` hides from git.
//! gitofish never commits them, but someone may have put a file where git doesn't look: SYNC reports
//! those that are new, the periodic check notifies them.
//!
//! The lists are kept by [`crate::reported`]: `<git_dirs>/<repo>.ignored` and `.ignored-notified`.
//!
//! Content module only: only root writes to `/etc`, and its `.gitignore` lists files that appear on their
//! own.
//
use crate::{ import::*, permissions::{ self, Segment, TreeOwner }, reported::IGNORED, submodule::Node, Target };


/// `<git_dirs>/<repo>.ignored`: the ignored files the last SYNC found.
//
pub fn seen_file( target: &Target ) -> PathBuf
{
	IGNORED.seen_file( target )
}


/// `<git_dirs>/<repo>.ignored-notified`: the ignored files the watch notified last.
//
pub fn notified_file( target: &Target ) -> PathBuf
{
	IGNORED.notified_file( target )
}


/// SYNC step 4: tell whoever's operation this is, and the journal, about the ignored files that weren't
/// there at the last SYNC. Never fails the operation: a failure is a warning.
//
pub(crate) fn report( target: &Target, nodes: &[Node] )
{
	if matches!( target.owner, TreeOwner::Root { .. } ) { return; }

	IGNORED.tell_new( target, now(target, nodes) );
}


/// The ignored files now, without those `ignored_quiet` matches.
//
fn now( target: &Target, nodes: &[Node] ) -> Result< Vec<String> >
{
	let quiet = match nodes.last()
	{
		Some( root ) => quiet( &root.repo, &target.branch_ref() )? ,
		None         => Vec::new()                                 ,
	};

	Ok( scan(nodes)?
		.into_iter()
		.filter(|path| !quiet.iter().any( |q| permissions::matches( q, &components(path) ) ))
		.collect())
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
