//! Checks and actions around a deploy (spec §8): commands a deploy runs, declared in `.gitofish.yml`
//! under `on_deploy`, plus built-in entries for the usual services.
//!
//! ```yaml
//! on_deploy:
//!   nginx:
//!     when : [ "nginx/**" ]
//!     check: nginx -t
//!     run  : systemctl reload nginx
//! ```
//!
//! - A **check** runs in DEPLOY, before the deploy branch moves: if it fails, the deploy fails and
//!   `old` is restored.
//! - An **action** runs in POST_GIT, after the deploy is final and before the lock is released: if it
//!   fails, the developer sees why, and the deploy stays.
//!
//! Only in a tree owned by root (the etc module): whoever pushes there is root already. In a content
//! tree, `on_deploy` fails the deploy (Q74): its file owner is shared by every site.
//
use
{
	crate :: { import::*, permissions::{ self, Segment, TreeOwner }, Target } ,

	nix :: { sys::signal::{ killpg, Signal }, sys::stat::{ umask, Mode }, unistd::Pid } ,

	std :: { os::unix::process::CommandExt, process::{ Command, Stdio }, thread::sleep, time::{ Duration, Instant } } ,
};


/// Where programs are looked for, and the `PATH` they get.
//
pub const PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";


/// The time a command may take, unless its entry says otherwise.
//
const TIMEOUT: Duration = Duration::from_secs(60);


/// Where systemd keeps unit files: a built-in entry for a service is skipped when its unit isn't in one.
//
const UNIT_DIRS: &[&str] = &[
	"/etc/systemd/system",
	"/run/systemd/system",
	"/usr/lib/systemd/system",
	"/lib/systemd/system",
];



/// An entry that comes with gitofish (spec §8.6).
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub struct BuiltIn
{
	/// Its name: `.gitofish.yml` replaces it, or turns it off, by this name.
	//
	pub name: &'static str,

	/// The patterns of the paths that trigger it.
	//
	pub when: &'static [&'static str],

	/// The check, if any.
	//
	pub check: Option<&'static [&'static str]>,

	/// The action, if any.
	//
	pub run: Option<&'static [&'static str]>,

	/// The service it reloads: skipped when systemd doesn't know it.
	//
	pub unit: Option<&'static str>,
}



/// The built-in entries of a root tree, in the order they run. `systemd` first: a changed unit and its
/// service's configuration in one push need the daemon-reload before the reload.
//
pub const BUILT_IN: &[BuiltIn] = &[
	BuiltIn
	{
		name : "systemd",
		when : &["systemd/**", "fstab", "crypttab"],
		check: None,
		run  : Some( &["systemctl", "daemon-reload"] ),
		unit : None,
	},
	BuiltIn
	{
		name : "sysctl",
		when : &["sysctl.conf", "sysctl.d/**"],
		check: None,
		run  : Some( &["sysctl", "--system"] ),
		unit : None,
	},
	BuiltIn
	{
		name : "udev",
		when : &["udev/rules.d/**"],
		check: None,
		run  : Some( &["udevadm", "control", "--reload"] ),
		unit : None,
	},
	BuiltIn
	{
		name : "sshd",
		when : &["ssh/sshd_config", "ssh/sshd_config.d/**"],
		check: None,
		run  : Some( &["systemctl", "try-reload-or-restart", "ssh"] ) ,
		unit : Some(  "ssh"                                         ) ,
	},
	BuiltIn
	{
		name : "nginx",
		when : &["nginx/**"],
		check: Some( &[ "nginx"    , "-t"                             ] ) ,
		run  : Some( &[ "systemctl", "try-reload-or-restart", "nginx" ] ) ,
		unit : Some(  "nginx"                                           ) ,
	},
	BuiltIn
	{
		name : "apache2",
		when : &["apache2/**"],
		check: Some( &[ "apache2ctl", "configtest"                       ] ) ,
		run  : Some( &[ "systemctl" , "try-reload-or-restart", "apache2" ] ) ,
		unit : Some(  "apache2"                                            ) ,
	},
	BuiltIn
	{
		name : "php-fpm",
		when : &["php/*/fpm/**"],
		check: None,
		run  : Some( &["systemctl", "try-reload-or-restart", "php*-fpm"] ),
		unit : None,
	},
	BuiltIn
	{
		name : "postfix",
		when : &["postfix/**"],
		check: Some( &[ "postfix"  , "check"                            ] ) ,
		run  : Some( &[ "systemctl", "try-reload-or-restart", "postfix" ] ) ,
		unit : Some(  "postfix"                                           ) ,
	},
	BuiltIn
	{
		name : "aliases"               ,
		when : &["aliases"]            ,
		check: None                    ,
		run  : Some( &["newaliases"] ) ,
		unit : None                    ,
	},
];



/// One entry of `on_deploy`, built in or from the file.
//
#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
pub struct Entry
{
	/// Its name, in messages and before each line of its output.
	//
	pub name: String,

	/// The patterns of the paths that trigger it. `None`: every deploy.
	//
	when: Option<Vec< Vec<Segment> >>,

	/// The check: a program and its arguments.
	//
	pub check: Option< Vec<String> >,

	/// The action: a program and its arguments.
	//
	pub run: Option< Vec<String> >,

	/// How long each command may take.
	//
	pub timeout: Duration,

	/// A built-in entry is skipped when what it needs isn't installed; one from the file fails then.
	//
	built_in: bool,

	/// The service a built-in entry reloads.
	//
	unit: Option<String>,
}



/// How `.gitofish.yml` declares an entry.
//
#[ derive( Debug, Deserialize ) ]
#[ serde( deny_unknown_fields ) ]
//
struct Declared
{
	#[ serde( default ) ]
	when: Option< Vec<String> >,
	#[ serde( default ) ]
	check: Option<CommandLine>,
	#[ serde( default ) ]
	run: Option<CommandLine>,
	#[ serde( default ) ]
	timeout: Option<u64>,
}


/// A command: a line split on spaces, or a list for arguments with spaces.
//
#[ derive( Debug, Deserialize ) ]
#[ serde( untagged ) ]
//
enum CommandLine
{
	Line( String      ) ,
	Args( Vec<String> ) ,
}



impl CommandLine
{
	fn args( self, name: &str ) -> Result< Vec<String> >
	{
		let args = match self
		{
			Self::Line( line ) => line.split_whitespace().map( String::from ).collect() ,
			Self::Args( args ) => args                                                  ,
		};

		if args.first().is_none_or( |p| p.is_empty() ) { bail!( "on_deploy '{name}': a command can't be empty" ); }

		Ok( args )
	}
}



impl Entry
{
	fn of_built_in( b: &BuiltIn ) -> Self
	{
		let words = |w: &[&str]| w.iter().map( |s| s.to_string() ).collect();

		Self
		{
			name    : b.name.to_string(),
			when    : Some( b.when.iter().map(|p| permissions::parse_pattern(p).expect( "a valid pattern" )).collect() ),
			check   : b.check .map( words )      ,
			run     : b.run   .map( words )      ,
			timeout : TIMEOUT                    ,
			built_in: true                       ,
			unit    : b.unit.map( String::from ) ,
		}
	}



	fn declared( name: &str, value: serde_norway::Value ) -> Result<Self>
	{
		let d: Declared = serde_norway::from_value( value ).with_context( || format!( "on_deploy '{name}'" ) )?;


		let when = d

			.when
			.map( |w| w.iter().map( |p| permissions::parse_pattern(p) ).collect::<Result< Vec<_> >>() )
			.transpose()?;


		let check = d.check.map( |c| c.args( name ) ).transpose()?;
		let run   = d.run.map( |c| c.args( name ) ).transpose()?;

		if check.is_none() && run.is_none() { bail!( "on_deploy '{name}': needs a check, a run, or both" ); }

		let timeout = match d.timeout
		{
			None    => TIMEOUT                                                              ,
			Some(0) => bail!( "on_deploy '{name}': the timeout must be at least 1 second" ) ,
			Some(s) => Duration::from_secs(s)                                               ,
		};

		Ok( Self
		{
			name    : name.to_string() ,
			when                       ,
			check                      ,
			run                        ,
			timeout                    ,
			built_in: false            ,
			unit    : None             ,
		})
	}



	/// Does a change to one of `changed` trigger it?
	//
	fn triggered( &self, changed: &[Vec<String>] ) -> bool
	{
		match &self.when
		{
			None         => true,
			Some( when ) => changed.iter().any( |path| when.iter().any( |p| permissions::matches( p, path ) ) )
		}
	}


	/// A built-in entry whose program or service isn't installed doesn't apply here.
	//
	fn installed( &self ) -> bool
	{
		let programs = self.check.iter().chain( self.run.iter() ).all( |c| program( &c[0] ).is_some() );


		let unit = self

			.unit
			.as_ref()
			.is_none_or( |u| UNIT_DIRS.iter().any( |d| Path::new(d).join( format!("{u}.service") ).exists() ) );


		programs && unit
	}
}



/// The entries of a root tree: the built-in ones, as `text` (the contents of `.gitofish.yml`) changes
/// them, then its own, in the order written.
//
pub fn parse( text: &str, built_in: &[BuiltIn] ) -> Result< Vec<Entry> >
{
	let mut entries: Vec<Entry> = built_in.iter().map( Entry::of_built_in ).collect();


	let Some( declared ) = on_deploy( text )?

	else
	{
		return Ok( entries );
	};


	for (key, value) in declared
	{
		let serde_norway::Value::String( name ) = key

		else
		{
			bail!( "an on_deploy name is not a string: {key:?}" )
		};


		let at = entries.iter().position( |e| e.built_in && e.name == name );

		match (value, at)
		{
			( serde_norway::Value::Bool(false), Some(i) ) =>
			{
				entries.remove(i);
			}

			( serde_norway::Value::Bool(false), None ) =>
			{
				bail!( "on_deploy '{name}: false' turns off a built-in entry, and there is none of that name" )
			}

			( value, Some(i) ) => entries[i] = Entry::declared( &name, value )?,

			( value, None ) =>
			{
				if entries.iter().any( |e| e.name == name ) { bail!( "on_deploy '{name}' appears twice" ); }

				entries.push( Entry::declared(&name, value)? );
			}
		}
	}


	Ok( entries )
}



/// The `on_deploy` mapping of `.gitofish.yml`, if it has one.
//
fn on_deploy( text: &str ) -> Result< Option<serde_norway::Mapping> >
{
	if text.trim().is_empty()
	{
		return Ok( None );
	}


	let value: serde_norway::Value = serde_norway::from_str( text )?;

	match value.get( "on_deploy" )
	{
		None                               |
		Some( serde_norway::Value::Null ) => Ok( None ),

		Some( serde_norway::Value::Mapping(m) ) => Ok(Some( m.clone() )),

		Some( other ) => bail!( "on_deploy must be a mapping of names to entries, not {other:?}" )
	}
}



/// The entries a deploy from `old` (zero on the first) to `new` runs, in order: those triggered by a
/// path that changed (on the first deploy, every path of `new`), and installed.
///
/// In a content tree there are none, and `on_deploy` is an error (Q74).
//
pub fn plan( repo: &Repository, owner: TreeOwner, old: Oid, new: Oid, built_in: &[BuiltIn] ) -> Result< Vec<Entry> >
{
	let text = permissions::text_of_commit( repo, new )?.unwrap_or_default();


	if let TreeOwner::Content = owner
	{
		if on_deploy( &text )?.is_some()
		{
			bail!
			(
				"on_deploy in {}: checks and actions exist only in the etc module, for now (spec §8.4)",
				permissions::FILE
			);
		}


		return Ok( Vec::new() );
	}


	let entries = parse( &text, built_in ).with_context( || format!( "{} in {new}", permissions::FILE ) )?;
	let changed = changed_paths( repo, old, new )?;

	Ok( entries
		.into_iter()
		.filter(|e| e.triggered( &changed ))
		.filter(|e|
		{
			let keep = !e.built_in || e.installed();

			if !keep { debug!( "on_deploy {}: not installed, skipped", e.name ) }

			keep
		})
		.collect())
}



/// The paths that differ between `old` and `new`, split in components. With `old` zero: every path of
/// `new`. A root tree has no submodules (spec §7.2).
//
fn changed_paths( repo: &Repository, old: Oid, new: Oid ) -> Result<Vec< Vec<String> >>
{
	let new_tree = repo.find_commit(new)?.tree()?;

	let old_tree = match old.is_zero()
	{
		true  => None                                   ,
		false => Some( repo.find_commit(old)?.tree()? ) ,
	};

	let diff      = repo.diff_tree_to_tree( old_tree.as_ref(), Some(&new_tree), None )?;
	let mut paths = Vec::new();


	for delta in diff.deltas()
	{
		for file in [delta.old_file(), delta.new_file()]
		{
			if let Some( path ) = file.path().and_then( Path::to_str )
			{
				let path: Vec<String> = path.split('/').map( String::from ).collect();

				if !paths.contains( &path ) { paths.push( path ) }
			}
		}
	}


	Ok( paths )
}



/// Run the checks of `entries`: the first that fails fails the deploy, with its output.
//
pub fn check( target: &Target, entries: &[Entry], old: Oid, new: Oid ) -> Result<()>
{
	for e in entries
	{
		let Some( args ) = &e.check

		else
		{
			continue;
		};


		let (ok, output) = execute( target, e, args, old, new )?;


		if !ok
		{
			bail!
			(
				"the check of on_deploy '{}' failed ({}): {}",
				e.name,
				args.join(" "),
				output.trim()
			);
		}


		debug!( "on_deploy {}: the check passed", e.name );
	}


	Ok(())
}



/// After a deploy that succeeded: what POST_GIT needs to run its actions, next to the repo lock.
//
pub fn schedule( target: &Target, transaction: &str, old: Oid, new: Oid ) -> Result<()>
{
	let file = pending_file( target );

	fs::write( &file, format!("{transaction} {old} {new}\n") ).with_context( || format!( "writing {}", file.display() ) )
}



/// In POST_GIT: run the actions of the deploy this transaction made, if any. Each one's output goes to
/// the developer, line by line, after its name. A failed action is reported, and the others still run:
/// the deploy is final.
//
pub fn run_pending( target: &Target, transaction: &str, built_in: &[BuiltIn] ) -> Result<()>
{
	let file = pending_file( target );

	let text = match fs::read_to_string( &file )
	{
		Ok( text ) => text                                                                 ,
		Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(())                     ,
		Err(e) => return Err(e).with_context( || format!( "reading {}", file.display() ) ) ,
	};

	// Removed first: a crash while the actions run must not run them again at the next operation.
	//
	fs::remove_file( &file ).with_context( || format!( "removing {}", file.display() ) )?;


	let [id, old, new] = text.split_whitespace().collect::<Vec<_>>()[..]

	else
	{
		bail!( "{}: unexpected contents '{}'", file.display(), text.trim() );
	};


	if id != transaction
	{
		warn!( "{}: actions of transaction {id} found in {}, not run", target.name, file.display() );
		return Ok(());
	}


	let (old, new) = ( Oid::from_str(old)?, Oid::from_str(new)? );
	let repo       = target.open()?;


	for e in plan( &repo, target.owner, old, new, built_in )?
	{
		let Some( args ) = &e.run

		else
		{
			continue;
		};


		match execute( target, &e, args, old, new )
		{
			Ok( (ok, output) ) =>
			{
				for line in output.lines()
				{
					eprintln!( "gitofish: {}: {line}", e.name );
				}


				if ok
				{
					info!
					(
						"{}: on_deploy {}: {} done" ,
						target.name                 ,
						e.name                      ,
						args.join(" ")              ,
					);
				}

				else
				{
					warn!
					(
						"{}: on_deploy {} failed: {}: {}" ,
						target.name                       ,
						e.name                            ,
						args.join(" ")                    ,
						output.trim()                     ,
					);

					eprintln!
					(
						"gitofish: {}: failed ({}). The deploy stays: fix it on the server, or push a fix",
						e.name         ,
						args.join(" ") ,
					);
				}
			}

			Err( error ) =>
			{
				warn!( "{}: on_deploy {}: {error:#}", target.name, e.name );
				eprintln!( "gitofish: {}: {error:#}. The deploy stays", e.name );
			}
		}
	}


	Ok(())
}



fn pending_file( target: &Target ) -> PathBuf
{
	target.lock.with_extension( "actions" )
}


/// A program, as an absolute path or found on [`PATH`].
//
pub(crate) fn program( name: &str ) -> Option<PathBuf>
{
	match name.starts_with('/')
	{
		true  => Some( PathBuf::from(name) ).filter( |p| p.is_file() )                        ,
		false => PATH.split(':').map( |d| Path::new(d).join( name ) ).find( |p| p.is_file() ) ,
	}
}



/// Run one command of an entry (spec §8.5), in the tree.
//
fn execute( target: &Target, entry: &Entry, args: &[String], old: Oid, new: Oid ) -> Result<(bool, String)>
{
	let Some( path ) = program( &args[0] )

	else
	{
		bail!( "on_deploy '{}': no program '{}' (looked for on {PATH})", entry.name, args[0] );
	};


	let old_text = if old.is_zero() { String::new() } else { old.to_string() };

	let env =
	[
		( "GITOFISH_REPO", target.name.clone() ) ,
		( "GITOFISH_OLD" , old_text            ) ,
		( "GITOFISH_NEW" , new.to_string()     ) ,
	];

	run_command
	(
		&path                                 ,
		&args[1..]                            ,
		&target.tree                          ,
		&env                                  ,
		None                                  ,
		entry.timeout                         ,
		&target.lock.with_extension("output") ,

	).with_context( || format!( "on_deploy '{}': running {}", entry.name, path.display() ) )
}



/// Run a command as gitofish runs every command it is configured with (spec §8.5, §9.3): no shell, in
/// `dir`, with a cleared environment but for the fixed `PATH`, `LANG` and `env`, stdin from the file
/// `stdin` or `/dev/null`, umask `022`, and a time limit, after which it is killed with its process
/// group. Its output goes to the file `output`, then is returned with whether it succeeded.
//
pub(crate) fn run_command
(
	program: &Path             ,
	args   : &[String]         ,
	dir    : &Path             ,
	env    : &[(&str, String)] ,
	stdin  : Option<&Path>     ,
	timeout: Duration          ,
	output : &Path             ,
)
	-> Result<(bool, String)>
{
	// A file, not a pipe: a daemon the command starts may keep a pipe open forever.
	//
	let out = fs::File::create( output ).with_context( || format!( "creating {}", output.display() ) )?;

	let input = match stdin
	{
		Some( path ) => Stdio::from( fs::File::open(path).with_context(|| format!( "opening {}", path.display() ))? ),
		None         => Stdio::null()
	};

	let mut command = Command::new( program );


	command

		.args         ( args              )
		.current_dir  ( dir               )
		.env_clear    ()
		.env          ( "PATH", PATH      )
		.env          ( "LANG", "C.UTF-8" )
		.envs         ( env.iter().map(|(k, v)| (k, v)) )
		.stdin        ( input             )
		.stdout       ( out.try_clone()?  )
		.stderr       ( out               )
		.process_group(0);


	// The umask is the process's: set it for the child only.
	//
	let before = umask( Mode::from_bits_truncate(0o022) );
	let child  = command.spawn();

	umask( before );

	let mut child = child.with_context( || format!( "starting {}", program.display() ) )?;

	let deadline = Instant::now() + timeout;


	let status = loop
	{
		if let Some( status ) = child.try_wait()?
		{
			break Some( status );
		}


		if Instant::now() >= deadline
		{
			let _ = killpg( Pid::from_raw(child.id() as i32), Signal::SIGKILL );
			let _ = child.wait();

			break None;
		}


		sleep( Duration::from_millis(20) );
	};


	let text = fs::read( output ).map( |b| String::from_utf8_lossy( &b ).into_owned() ).unwrap_or_default();
	let _    = fs::remove_file( output );

	match status
	{
		Some( status ) =>
		{
			let mut text = text;


			if !status.success()
			{
				text.push_str( &format!("\n({status})") )
			}


			Ok( ( status.success(), text ) )
		}

		None => Ok( ( false, format!( "{text}\n(killed after {} seconds)", timeout.as_secs() ) ) )
	}
}
