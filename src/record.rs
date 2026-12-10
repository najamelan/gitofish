//! The deploy record and RECOVER (spec §6.3): a deploy finishes or is undone, also across a crash.
//!
//! A deploy changes the tree before git moves the bare repo's ref (P8). Between the two, a crash, or a
//! ref update that fails (git then doesn't run the hook's `aborted` state, §91.4), leaves the tree at
//! `new` and the bare repo at `old`, and the next SYNC would push `new`: a push the developer saw fail
//! would land. So the deploy writes down what it does before it changes the tree, and every operation
//! that takes the lock first looks at what is written there.
//
use crate   :: { import::*, actions, deploy, failure, lock, submodule::Node, sync, Target } ;
use std::io :: Write as _ ;


/// How far a deploy got.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub enum State
{
	/// The deploy step is changing the tree.
	//
	Deploying,

	/// The deploy step succeeded; the hook's `committed` state runs the actions, then removes the record.
	//
	Deployed,

	/// The deploy failed, and so did the restore of `old`: every operation tries again first.
	//
	RestoreFailed,
}



impl State
{
	fn as_str( self ) -> &'static str
	{
		match self
		{
			Self::Deploying     => "deploying"      ,
			Self::Deployed      => "deployed"       ,
			Self::RestoreFailed => "restore-failed" ,
		}
	}


	fn parse( text: &str ) -> Option<Self>
	{
		match text
		{
			"deploying"      => Some( Self::Deploying     ) ,
			"deployed"       => Some( Self::Deployed      ) ,
			"restore-failed" => Some( Self::RestoreFailed ) ,
			_                => None                        ,
		}
	}
}



/// The record of a deploy: `<old> <new> <state>`, `old` zero on the first push.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub struct Record
{
	/// What the bare repo's deploy branch pointed to before the push.
	//
	pub old: Oid,

	/// The pushed commit.
	//
	pub new: Oid,

	/// How far the deploy got.
	//
	pub state: State,
}


/// The record file of a repo: `<git_dirs>/<repo>.deploy`, next to the lock.
//
pub fn path( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "deploy" )
}



/// The record, if there is one.
//
pub fn read( target: &Target ) -> Result< Option<Record> >
{
	let file = path( target );

	let text = match fs::read_to_string( &file )
	{
		Ok( text ) => text                                                                 ,
		Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok( None )                 ,
		Err(e) => return Err(e).with_context( || format!( "reading {}", file.display() ) ) ,
	};

	let fields = text.split_whitespace().collect::<Vec<_>>();


	let parsed = match fields[..]
	{
		[old, new, state] =>
		{
			match ( Oid::from_str(old), Oid::from_str(new), State::parse(state) )
			{
				( Ok(old), Ok(new), Some(state) ) => Some( Record { old, new, state } ) ,
				_ => None                                                               ,
			}
		}

		_ => None
	};


	parsed.map( Some ).ok_or_else( || anyhow!( "{}: unexpected contents '{}'", file.display(), text.trim() ) )
}



/// Write the record, so that a crash leaves either the old contents or the new ([`write_atomic`]).
//
pub fn write( target: &Target, record: Record ) -> Result<()>
{
	let file = path( target );
	let text = format!( "{} {} {}\n", record.old, record.new, record.state.as_str() );

	write_atomic( &file, &text ).with_context( || format!( "writing the deploy record {}", file.display() ) )
}



/// Write `text` to `file` through a new file that is synced and renamed over it: a crash leaves either
/// the old contents or the new, never a part.
//
pub(crate) fn write_atomic( file: &Path, text: &str ) -> io::Result<()>
{
	let name = file.file_name().unwrap_or_default().to_string_lossy();
	let new  = file.with_file_name( format!("{name}-new") );

	let mut out = fs::File::create( &new )?;

	out.write_all( text.as_bytes() )?;
	out.sync_all()?;
	fs::rename( &new, file )?;

	// The rename itself must reach the disk too.
	//
	fs::File::open( file.parent().unwrap_or(Path::new("/")) )?.sync_all()
}



/// Remove the record. No record is fine.
//
pub fn remove( target: &Target ) -> Result<()>
{
	let file = path( target );

	match fs::remove_file( &file )
	{
		Err(e) if e.kind() != io::ErrorKind::NotFound =>
		{
			Err(e).with_context( || format!( "removing the deploy record {}", file.display() ) )
		}

		_ => Ok(())
	}
}



/// Take the repo lock for `holder`, waiting at most the target's limit (spec §6.4), then RECOVER. If
/// RECOVER fails, the lock is released again and the operation must stop.
//
pub fn lock_and_recover( target: &Target, holder: lock::Holder ) -> Result<()>
{
	lock::acquire
	(
		&target.lock,
		holder,
		target.lock_timeout,
		|other|
		{
			say!( "gitofish: waiting for another operation on '{}' to finish (transaction {})", target.name, other.pid )
		},
	)?;


	if let Err( error ) = recover( target )
	{
		lock::release( &target.lock, holder )?;
		return Err( error );
	}


	Ok(())
}



/// RECOVER under the repo lock, held by this process: `gitofish recover` (spec §6.7 E50).
//
pub fn recover_locked( target: &Target ) -> Result<()>
{
	let holder = lock::Holder::of_transaction( &std::process::id().to_string() )?;

	lock_and_recover( target, holder )?;
	lock::release( &target.lock, holder )
}



/// RECOVER (spec §6.3): finish or undo a deploy that didn't end, before anything else is done under the
/// lock. The bare repo's real branch tells whether the deploy landed.
//
pub fn recover( target: &Target ) -> Result<()>
{
	let Some( record ) = read( target )?

	else
	{
		return Ok(());
	};


	warn!
	(
		"{}: a deploy of {} (was {}) didn't end: {}" ,
		target.name                                  ,
		record.new                                   ,
		record.old                                   ,
		record.state.as_str()                        ,
	);

	let root = Node
	{
		repo : target.open()?      ,
		path : String::new()       ,
		label: target.name.clone() ,
	};

	let bare = sync::remote_branch( &root, &target.branch_ref() )?;


	// It landed: the ref moved, but the `committed` state, which runs the actions, didn't run or didn't
	// end. They are reported, not run: an action never runs twice (spec §8.3), nor in someone else's
	// operation.
	//
	if bare == Some( record.new )
	{
		let names = actions::names( target, record.old, record.new )?;


		if !names.is_empty()
		{
			let message = format!
			(
				"the deploy of {} landed, but its actions never ran: {}. Run them by hand if they are still needed.",
				record.new       ,
				names.join(", ") ,
			);

			warn!( "{}: {message}", target.name );
			failure::unrun( target, &message );
		}


		return remove( target );
	}


	// It didn't land. On a fresh tree (old zero), whatever the bare repo has, undoing means forgetting the
	// branch. Otherwise the bare repo must still be at old: anything else was changed by hand.
	//
	if !record.old.is_zero() && bare != Some( record.old )
	{
		bail!
		(
			"the record {} says a deploy of {} (was {}) didn't end, but the bare repo of '{}' is at {}: \
			 it was changed by hand. Repair the tree, then remove the record",
			path(target).display(),
			record.new,
			record.old,
			target.name,
			bare.map_or("no commit".into(), |b| b.to_string()),
		);
	}


	// Undo it. A first push leaves its files, but the tree counts as fresh again (E29).
	//
	let undone = match record.old.is_zero()
	{
		true  => deploy::forget( &root.repo, target )                     ,
		false => deploy::restore( &root, target, record.old, record.new ) ,
	};

	match undone
	{
		Ok(()) =>
		{
			warn!
			(
				"{}: the deploy of {} didn't land, the tree is back at {}",
				target.name, record.new, record.old
			);

			remove( target )
		}

		Err( error ) =>
		{
			write( target, Record { state: State::RestoreFailed, ..record } )?;

			Err( error.context(format!
			(
				"restoring {} after a deploy of {} that didn't end (the record {} stays)" ,
				record.old                                                                ,
				record.new                                                                ,
				path(target).display()                                                    ,
			)))
		}
	}
}
