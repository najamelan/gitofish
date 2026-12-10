//! Package installs in a root tree (spec §7.8): apt's `DPkg::Pre-Invoke` and `DPkg::Post-Invoke`
//! hooks, so that a package's changes to `/etc` are a commit named after the packages, not an
//! unexplained `SECURITY` commit.
//!
//! - `pre`: take the repo lock for the apt process, SYNC (a change made before is a commit of its own),
//!   save the list of installed packages.
//! - `post`: commit everything with a message from the package changes, push, release the lock.
//!
//! The lock is held from `pre` to `post`, so no deploy runs while dpkg changes the tree. Its holder is
//! the apt process: a lock left by an apt that died is taken over as stale. A hook never stops apt: the
//! caller reports errors and exits 0 (and apt.conf adds `|| true`).
//
use crate :: { import::*, actions, lock::{ self, Holder }, record, sync, Identity, Target } ;
use std   :: { collections::BTreeMap, time::Duration                                      } ;


/// Where `dpkg-query` is. A fixed path, not `PATH`.
//
const DPKG_QUERY: &str = "/usr/bin/dpkg-query";


/// The installed packages: name (with the architecture for multi-arch ones) to version.
//
pub type Packages = BTreeMap<String, String>;


/// apt's hook before dpkg runs.
//
pub fn pre( target: &Target, identity: &Identity ) -> Result<()>
{
	let holder = apt_process()?;

	take_lock( target, holder )?;

	// From here, an error must not leave the lock to an apt run that goes on for minutes.
	//
	let result = sync::sync_with( target, identity, sync::MESSAGE ).and_then( |_| save( target, &installed(target)? ) );


	if result.is_err()
	{
		lock::release( &target.lock, holder )?;
	}


	result
}



/// apt's hook after dpkg ran.
///
/// The lock still held by the apt process says that `pre` succeeded: the changes made before apt are
/// committed already, and the rest is apt's. Otherwise (spec §6.7 E51, E56) `pre` failed, and changes by
/// hand may be among them: they are committed with the `SECURITY` message, the package changes in the
/// body. Such a `post` doesn't wait for the lock: busy, it leaves the changes to the next SYNC.
//
pub fn post( target: &Target, identity: &Identity ) -> Result<()>
{
	let holder    = apt_process()?;
	let after_pre = lock::held_by( &target.lock, holder )?;


	if !after_pre
	{
		if !lock::try_acquire( &target.lock, holder )?
		{
			say!( "gitofish: '{}' is busy, the changes of this apt run are left to the next sync", target.name );
			return Ok(());
		}


		if let Err( error ) = record::recover( target )
		{
			lock::release( &target.lock, holder )?;
			return Err( error );
		}
	}


	let result = (|| -> Result<()>
	{
		let after = installed( target )?;

		let packages = match saved( target )?
		{
			Some( before ) => message( &before, &after )                                            ,
			None           => "apt: dpkg ran (the package list from before is missing)".to_string() ,
		};


		let message = match after_pre
		{
			true => packages,

			false =>
			{
				format!
				(
					"{}\n\nThe apt hook before dpkg failed: changes made before apt may be among these.\n\n{packages}\n",
					sync::MESSAGE,
				)
			}
		};


		sync::sync_with( target, identity, &message )?;
		save( target, &after )
	})();


	let released = lock::release( &target.lock, holder );

	result.and( released )
}



/// The commit message for the package changes between `before` and `after`. Up to three changes on
/// the subject line, more in the body.
//
pub fn message( before: &Packages, after: &Packages ) -> String
{
	let mut installed = Vec::new();
	let mut upgraded  = Vec::new();
	let mut removed   = Vec::new();


	for (name, version) in after
	{
		match before.get( name )
		{
			None                        => installed.push( format!("{name} {version}"        ) ) ,
			Some(old) if old != version => upgraded .push( format!("{name} {old} → {version}") ) ,
			Some(_)                     => {}
		}
	}


	for name in before.keys().filter( |n| !after.contains_key( *n ) )
	{
		removed.push( name.clone() );
	}


	let count = installed.len() + upgraded.len() + removed.len();

	if count == 0 { return "apt: no package changed".to_string() }


	let parts = |short: bool| -> Vec<String>
	{
		[
			( "installed", &installed ) ,
			( "upgraded" , &upgraded  ) ,
			( "removed"  , &removed   ) ,
		]

		.into_iter()
		.filter( |(_, list)| !list.is_empty() )
		.map( |(what, list)| match short
		{
			true  => format!( "{what} {}", list.len()      ) ,
			false => format!( "{what} {}", list.join(", ") ) ,
		})
		.collect()
	};


	if count <= 3
	{
		return format!( "apt: {}", parts(false).join(", ") );
	}


	let mut text = format!( "apt: {} packages\n", parts(true).join(", ") );


	for (what, list) in [
		( "installed", &installed ) ,
		( "upgraded" , &upgraded  ) ,
		( "removed"  , &removed   ) ,
	]
	{
		for item in list
		{
			text.push_str( &format!("\n{what} {item}") );
		}
	}


	text.push( '\n' );
	text
}



/// Parse `dpkg-query` output: `<status>\t<package>\t<version>` lines; only installed packages count.
//
pub fn parse_packages( text: &str ) -> Packages
{
	text

		.lines()
		.filter_map( |line|
		{
			let mut fields = line.split( '\t' );

			match ( fields.next(), fields.next(), fields.next() )
			{
				( Some("installed"), Some(name), Some(version) ) => Some( ( name.to_string(), version.to_string() ) ),
				_ => None
			}
		})
		.collect()
}



/// The installed packages, from `dpkg-query`, which gets 60 seconds (spec §6.4).
//
fn installed( target: &Target ) -> Result<Packages>
{
	let args =
	[
		"--show".to_string(),
		"--showformat=${db:Status-Status}\t${binary:Package}\t${Version}\n".to_string(),
	];

	let output = target.lock.with_extension( "dpkg-output" );


	let (ok, text) = actions::run_command
	(
		Path::new(DPKG_QUERY)   ,
		&args                   ,
		Path::new("/")          ,
		&[]                     ,
		None                    ,
		Duration::from_secs(60) ,
		&output                 ,

	).with_context( || format!( "running {DPKG_QUERY}" ) )?;


	if !ok { bail!( "{DPKG_QUERY} failed: {}", text.trim() ); }

	Ok( parse_packages(&text) )
}



/// The package list, next to the lock: `<git_dirs>/<repo>.packages`.
//
fn list_path( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "packages" )
}


fn save( target: &Target, packages: &Packages ) -> Result<()>
{
	let text: String = packages.iter().map( |(n, v)| format!( "installed\t{n}\t{v}\n" ) ).collect();

	// A cut list would make the next `post` claim hundreds of installs (spec §6.7 E55).
	//
	record::write_atomic( &list_path(target), &text )

		.with_context( || format!( "writing {}", list_path(target).display() ) )
}


fn saved( target: &Target ) -> Result< Option<Packages> >
{
	match fs::read_to_string( list_path(target) )
	{
		Ok( text ) => Ok(Some( parse_packages(&text) ))                                          ,
		Err(e) if e.kind() == io::ErrorKind::NotFound => Ok( None )                              ,
		Err(e) => Err(e).with_context( || format!( "reading {}", list_path(target).display() ) ) ,
	}
}


fn take_lock( target: &Target, holder: Holder ) -> Result<()>
{
	record::lock_and_recover( target, holder )
}



/// The apt process: the first ancestor that isn't a shell, and above it, the processes of the same
/// program. apt runs each hook in a child of its own (`apt-get` under `apt-get`), through `sh -c`: the
/// child is gone after the hook, and a lock it held would be stale while dpkg runs (seen in the VM).
//
fn apt_process() -> Result<Holder>
{
	let mut pid = nix::unistd::getppid().as_raw() as u32;
	let mut app = None;


	for _ in 0..16
	{
		let (name, ppid) = process(pid)?;

		if ppid <= 1 { break }


		match &app
		{
			None if matches!( name.as_str(), "sh" | "dash" | "bash" ) => {}

			None =>
			{
				let (parent, _) = process( ppid )?;

				if parent != name { break }

				app = Some( name );
			}

			Some(app) =>
			{
				let (parent, _) = process( ppid )?;

				if parent != *app { break }
			}
		}


		pid = ppid;
	}


	Holder::of_transaction( &pid.to_string() )
}



/// The command name and the parent of process `pid`, from `/proc/<pid>/stat`.
//
fn process( pid: u32 ) -> Result<(String, u32)>
{
	let stat =

		fs::read_to_string( format!("/proc/{pid}/stat") ).with_context( || format!( "reading /proc/{pid}/stat" ) )?;


	let (head, rest) = stat.rsplit_once(')').ok_or_else( || anyhow!( "unexpected /proc/{pid}/stat" ) )?;
	let name         = head.split_once('(').map( |(_, n)| n ).unwrap_or_default();


	let ppid: u32 = rest

		.split_whitespace()
		.nth(1)
		.and_then( |p| p.parse().ok() )
		.ok_or_else( || anyhow!( "unexpected /proc/{pid}/stat" ) )?;


	Ok( ( name.to_string(), ppid ) )
}
