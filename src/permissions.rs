//! FIX-PERMISSIONS (spec §2.2, Q64): set the modes that git does not carry from the developer's machine
//! to the server.
//!
//! The developer declares them in `.gitofish.yml` at the root of the superproject. gitofish applies them
//! as the file owner, without root: every file belongs to the file owner and the runtime group (T3), so
//! changing modes needs no other rights, and pushing to a repo gives nobody root. The file is data,
//! parsed here, never code that runs.
//!
//! ```yaml
//! permissions:
//!   uploads    : 2770
//!   config.php : 0600
//!   "**/*.sh"  : 0750
//! ```
//!
//! The runtime user may write to parts of the tree (uploads). So:
//! - the rules are read from the commit, never from the tree;
//! - the walk never follows a symlink: every path is opened relative to its parent directory with
//!   `O_NOFOLLOW`, and its mode is changed through that handle. Swapping a path for a symlink during the
//!   walk can't redirect a change;
//! - paths the file owner doesn't own are left alone: they are the runtime user's, and the file owner
//!   couldn't change them anyway.
//!
//! A tree owned by root (the etc module, spec §7.4) differs: rules may name an owner and a group
//! (`0640 root:shadow`), the defaults are `root:root`, files `0600` (`0700` executable), directories
//! `0700` without a forced setgid, and only tracked paths and the directories that hold them are set:
//! untracked files in `/etc` (`mtab`, `ld.so.cache`) keep their modes.
//
use crate::import::*;



use
{
	nix::unistd      :: { fchownat, Gid, Group, Uid, User                                               } ,
	nix              :: { dir::Dir, fcntl::{ openat, AtFlags, OFlag }                                   } ,
	nix              :: { sys::stat::{ fchmod, fstat, fstatat, FileStat, Mode, SFlag }, unistd::geteuid } ,
	std::collections :: { HashMap, HashSet                                                              } ,
};



use std::{ os::fd::{ AsRawFd, OwnedFd }, os::unix::fs::{ MetadataExt, PermissionsExt } };


/// The per-repo settings file, at the root of the superproject.
//
pub const FILE: &str = ".gitofish.yml";


/// Mode of directories without a rule (T3): setgid, so new files keep the runtime group.
//
const DEFAULT_DIR: u32 = 0o2750;


/// Mode of files without a rule (T3); with git's executable bit: `0750`.
//
const DEFAULT_FILE: u32 = 0o640;


/// Mode of directories without a rule in a root tree (spec §7.4).
//
const ROOT_DIR: u32 = 0o700;


/// Mode of files without a rule in a root tree; with git's executable bit: `0700`.
//
const ROOT_FILE: u32 = 0o600;


/// The bits a rule may set: rwx for the owner and the group, r-x for others, setgid and sticky (on
/// directories only). Never setuid, never write for others.
//
const ALLOWED: u32 = 0o3775;


/// `.gitofish.yml`. Unknown keys are an error: a typo must not be ignored.
//
#[ derive( Debug, Deserialize ) ]
#[ serde( deny_unknown_fields ) ]
//
struct Settings
{
	#[ serde( default ) ]
	//
	permissions: serde_norway::Mapping,

	/// Checks and actions (spec §8): parsed by [`crate::actions`], known here so it isn't unknown.
	//
	#[ serde( default, rename = "on_deploy" ) ]
	//
	_on_deploy: serde_norway::Value,

	/// Ignored files SYNC never reports (spec §2.2 SYNC step 4): paths or patterns.
	//
	#[ serde( default ) ]
	//
	ignored_quiet: Vec<String>,
}



/// The `ignored_quiet` patterns of `.gitofish.yml` (spec §2.2 SYNC step 4).
//
pub(crate) fn ignored_quiet( text: &str ) -> Result<Vec< Vec<Segment> >>
{
	if text.trim().is_empty()
	{
		return Ok( Vec::new() );
	}


	let settings: Settings = serde_norway::from_str( text )?;

	settings

		.ignored_quiet
		.iter()
		.map( |p| parse_pattern(p).with_context( || format!( "ignored_quiet: '{p}'" ) ) )
		.collect()
}



/// The permission rules of a commit, in the order of the file: the last rule that matches a path wins.
//
#[ derive( Debug, Clone, Default, PartialEq, Eq ) ]
//
pub struct Rules
{
	rules: Vec<Rule>,
}



#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
struct Rule
{
	/// As written, for messages.
	//
	key: String,

	/// One per path component.
	//
	pattern: Vec<Segment>,

	/// No `*` or `?`: the path must exist.
	//
	literal: bool,

	mode: u32,

	/// The owner and group, by name: only in a root tree. `None`: root.
	//
	owner: Option<String>,
	group: Option<String>,
}



/// Who a tree belongs to, which decides how FIX-PERMISSIONS sets it (spec §7.4).
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub enum TreeOwner
{
	/// The file owner of a content instance: modes only, on the paths it owns.
	//
	Content,

	/// Root: owners and modes, on the tracked paths. `uid` and `gid` are the owner and group of a path
	/// no rule names: root's, except in tests, which can't be root.
	//
	Root
	{
		/// The owner of a path no rule names.
		//
		uid: u32,

		/// The group of a path no rule names.
		//
		gid: u32,
	},
}



impl TreeOwner
{
	/// From the effective uid of this process: gitofish runs as the file owner.
	//
	pub fn of_process() -> Self
	{
		match geteuid().is_root()
		{
			true  => Self::Root { uid: 0, gid: 0 } ,
			false => Self::Content                 ,
		}
	}
}


#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
pub(crate) enum Segment
{
	/// `**`: any number of components, none included.
	//
	Any,

	/// One component, with `*` and `?` matching within it.
	//
	Glob( String ),
}



impl Rules
{
	/// The rules of `.gitofish.yml` in `commit`, none when it has no such file.
	//
	pub fn of_commit( repo: &Repository, commit: Oid ) -> Result<Self>
	{
		let Some( text ) = text_of_commit( repo, commit )?

		else
		{
			return Ok( Self::default() );
		};


		Self::parse( &text ).with_context( || format!( "{FILE} in {commit}" ) )
	}



	/// Parse the contents of `.gitofish.yml`.
	//
	pub fn parse( text: &str ) -> Result<Self>
	{
		if text.trim().is_empty()
		{
			return Ok( Self::default() );
		}


		let settings: Settings = serde_norway::from_str( text )?;
		let plain = plain_numbers( text );

		// Checked with the rules, so that a typo fails the deploy, not every later SYNC.
		//
		ignored_quiet( text )?;
		let mut rules = Vec::new();


		for (key, value) in settings.permissions
		{
			let serde_norway::Value::String(key) = key

			else
			{
				bail!( "a permissions key is not a string: {key:?}" )
			};


			// Unquoted, `0640` is a string to YAML, but `2770` is a number. Either way, the digits are the
			// mode, read as octal. In a root tree an owner may follow: `0640 root:shadow`.
			//
			let text = match &value
			{
				serde_norway::Value::String( text ) => text.clone(),

				serde_norway::Value::Number(n) if n.as_u64().is_some_and( |n| plain.contains( &n.to_string() ) ) =>
				{
					n.to_string()
				}

				other =>
				{
					bail!
					(
						"the mode of '{key}' must be octal digits like 0640, not {other:?} (YAML's 0o, 0x and 0b numbers mean something else)"
					)
				}
			};


			let mut words = text.split_whitespace();
			let mode      = words.next().unwrap_or_default();
			let mode      = parse_mode( mode ).with_context( || format!( "the mode of '{key}'" ) )?;


			let (owner, group) = match ( words.next(), words.next() )
			{
				( None     , _    ) => (None, None)                                                           ,
				( Some(who), None ) => parse_owner(who).with_context( || format!( "the owner of '{key}'" ) )? ,

				( Some(_), Some(_) ) =>
				{
					bail!( "'{key}': expected a mode and an owner, like \"0640 root:shadow\", got '{text}'" )
				}
			};


			let pattern = parse_pattern( &key )?;
			let literal = !key.contains( ['*', '?'] );

			rules.push( Rule
			{
				key     ,
				pattern ,
				literal ,
				mode    ,
				owner   ,
				group   ,
			});
		}


		Ok( Self { rules } )
	}



	/// Set the modes in `tree`, submodules included. The root of the tree is left as it is: an admin may
	/// have created it (CREATE step 1).
	///
	/// - [`TreeOwner::Content`]: the mode of every file and directory the file owner owns. Owners in the
	///   rules are an error. `tracked` is not used.
	/// - [`TreeOwner::Root`]: owner, group and mode of every path in `tracked` (the tracked files and the
	///   directories that hold them, `/` between components, see [`tracked`]).
	//
	pub fn apply( &self, tree: &Path, owner: TreeOwner, tracked: &HashSet<String>, group: Option<u32> ) -> Result<()>
	{
		self.apply_with( tree, owner, tracked, group, Names::Strict )
	}


	/// [`Self::apply`] for a restore: a user or group the server no longer has leaves the owner or group
	/// of its paths as it is, with a warning (spec §6.7 E45). A restore must not fail on what was so before
	/// the push.
	//
	pub fn apply_restoring( &self, tree: &Path, owner: TreeOwner, tracked: &HashSet<String>, group: Option<u32> )

		-> Result<()>
	{
		self.apply_with( tree, owner, tracked, group, Names::Lenient )
	}



	/// What [`Self::apply`] would refuse that the commit alone shows: owners in a content tree, a user
	/// or group the server doesn't have, a literal rule for a path a root tree doesn't track. Checked
	/// before a deploy changes the tree (spec §6.7 E44).
	//
	pub fn check( &self, owner: TreeOwner, tracked: &HashSet<String> ) -> Result<()>
	{
		let TreeOwner::Root { uid, gid } = owner

		else
		{
			if let Some( rule ) = self.rules.iter().find( |r| r.owner.is_some() || r.group.is_some() )
			{
				bail!( "'{}' in {FILE}: owners can only be set in a tree that belongs to root", rule.key );
			}


			return Ok(());
		};


		Ids::resolve( self, uid, gid )?;

		let paths: Vec< Vec<String> > = tracked.iter().map( |p| p.split('/').map( String::from ).collect() ).collect();


		for rule in self.rules.iter().filter( |r| r.literal )
		{
			if !paths.iter().any( |p| matches( &rule.pattern, p ) )
			{
				bail!( "'{}' in {FILE} is not a tracked path", rule.key );
			}
		}


		Ok(())
	}



	fn apply_with( &self, tree: &Path, owner: TreeOwner, tracked: &HashSet<String>, group: Option<u32>, names: Names )

		-> Result<()>
	{
		let root = fs::File::open( tree ).with_context( || format!( "opening {}", tree.display() ) )?;


		let ids = match owner
		{
			TreeOwner::Content =>
			{
				if let Some( rule ) = self.rules.iter().find( |r| r.owner.is_some() || r.group.is_some() )
				{
					bail!( "'{}' in {FILE}: owners can only be set in a tree that belongs to root", rule.key );
				}


				None
			}

			TreeOwner::Root { uid, gid } => Some( Ids::resolve_with(self, uid, gid, names)? )
		};


		let mut walk = Walk
		{
			rules  : self                                                      ,
			uid    : geteuid().as_raw()                                        ,
			found  : vec![false; self.rules.len()]                             ,
			ids                                                                ,
			tracked                                                            ,
			group  : group.filter( |_| matches!( owner, TreeOwner::Content ) ) ,
		};

		walk.dir( &OwnedFd::from(root), &mut Vec::new() )?;


		for (rule, found) in self.rules.iter().zip( walk.found )
		{
			if rule.literal && !found
			{
				match owner
				{
					TreeOwner::Content =>
					{
						bail!
						(
							"'{}' in {FILE} doesn't exist in the tree: commit it, or remove its rule \
						 (git keeps no empty folder: for one, commit a file in it, an empty .keep)",
							rule.key,
						)
					}

					TreeOwner::Root { .. } => bail!( "'{}' in {FILE} is not a tracked path", rule.key )
				}
			}
		}


		Ok(())
	}



	/// The mode of the last rule that matches `path`; marks literal rules as found.
	//
	fn mode_of( &self, path: &[String], found: &mut [bool] ) -> Option<(usize, u32)>
	{
		let mut last = None;


		for (i, rule) in self.rules.iter().enumerate()
		{
			if matches( &rule.pattern, path )
			{
				found[i] = true;
				last     = Some( (i, rule.mode) );
			}
		}


		last
	}
}



/// The values written as plain digits, unquoted (`uploads: 2770`). YAML reads them as decimal numbers,
/// but it also reads `0o640`, `0x1a0` or `0b111` as numbers, whose decimal digits would be a different
/// mode. So a number is a mode only when it was written as plain digits.
///
/// Block style only, one `key: value` per line: anything else (flow style, a key with ` #` in it) is
/// simply not found here, and the mode is refused rather than misread.
//
fn plain_numbers( text: &str ) -> HashSet<String>
{
	text

		.lines()
		.filter_map( |line|
		{
			let line       = line.split( " #" ).next()?;
			let (_, value) = line.rsplit_once(':')?;
			let value      = value.trim();

			(
				   !value.is_empty()
				&&  value.bytes().all( |b| b.is_ascii_digit() )

			).then( || value.to_string() )
		})
		.collect()
}



/// A mode: 3 or 4 octal digits, only [`ALLOWED`] bits.
//
fn parse_mode( text: &str ) -> Result<u32>
{
	if    !(3..=4).contains( &text.len() )
	   || !text.bytes().all( |b| (b'0'..=b'7').contains( &b ) )
	{
		bail!( "'{text}' is not an octal mode like \"0640\"" );
	}


	let mode = u32::from_str_radix( text, 8 )?;

	if mode & 0o4000 != 0 { bail!( "'{text}': setuid is not allowed" ) }
	if mode & 0o0002 != 0 { bail!( "'{text}': write for others is not allowed" ) }
	if mode & !ALLOWED != 0 { bail!( "'{text}' has bits that are not allowed" ) }

	Ok( mode )
}



/// In a root tree, record owners and modes changed on the server (spec §7.5): compare every path git
/// tracks or would track with what `.gitofish.yml` in the tree declares for it, and append an exact rule
/// for each difference, so that the file says again what is on disk. SYNC then commits the file with
/// the rest. Returns the paths recorded.
///
/// - A `.gitofish.yml` that doesn't parse is left alone, with a warning: failing here would block every
///   fetch and push, and so the fix. The deploy of a fixed file applies it.
/// - A mode no rule can express (setuid, write for others, setgid on a file) fails: such a file appearing
///   in `/etc` must not pass quietly.
//
pub fn record_changes( repo: &Repository, tree: &Path, uid: u32, gid: u32 ) -> Result< Vec<String> >
{
	let file = tree.join( FILE );

	let mut text = match fs::read_to_string( &file )
	{
		Ok( text ) => text                                                       ,
		Err(e) if e.kind() == io::ErrorKind::NotFound => String::new()           ,
		Err(e) => return Err(e).context( format!("reading {}", file.display()) ) ,
	};

	let paths = to_track( repo )?;

	// Rules for files deleted on the server go with them: a literal rule must name a tracked path, and
	// would fail every deploy (spec §7.5).
	//
	let removed = match Rules::parse( &text )
	{
		Ok ( rules ) => deleted_rules( repo, &rules, &paths )? ,
		Err( _     ) => Vec::new()                             ,
	};


	if !removed.is_empty()
	{
		text = remove_rules( &text, &removed );
	}


	let parsed = Rules::parse( &text ).and_then( |rules|
	{
		let ids = Ids::resolve( &rules, uid, gid )?;
		Ok( (rules, ids) )
	});


	let (rules, ids) = match parsed
	{
		Ok( both ) => both,

		Err(e) =>
		{
			warn!
			(
				"{}: {e:#}: owners and modes changed on the server are not recorded until it is fixed",
				file.display(),
			);

			return Ok( Vec::new() );
		}
	};


	let (changes, inexpressible) = differences( tree, &rules, &ids, paths )?;

	refuse_inexpressible( tree, &inexpressible )?;

	write_recorded( tree, text, &rules, changes, &removed )
}



/// In a content tree, the same as [`record_changes`] for modes (spec §2.2 SYNC step 1), on `paths`: those
/// the next commit tracks in every repo of the tree. Fails on a path the file owner owns with a group other
/// than `group`, the runtime group. Returns the paths the file owner doesn't own, with their owner.
//
pub fn record_content_changes( repo: &Repository, tree: &Path, paths: Vec<String>, uid: u32, group: Option<u32> )

	-> Result< Vec<(String, u32)> >
{
	let mut foreign     = Vec::new();
	let mut wrong_group = Vec::new();
	let mut owned       = Vec::new();


	for path in paths.iter().cloned()
	{
		let Ok( meta ) = fs::symlink_metadata( tree.join(&path) )

		else
		{
			continue;
		};


		if !meta.file_type().is_file() && !meta.file_type().is_dir()
		{
			continue;
		}


		if meta.uid() != uid
		{
			foreign.push( ( path, meta.uid() ) );
		}

		else if group.is_some_and( |g| meta.gid() != g )
		{
			wrong_group.push( ( path, meta.gid() ) );
		}

		else { owned.push( path ); }
	}


	if !wrong_group.is_empty()
	{
		let name = |gid: u32| Group::from_gid( Gid::from_raw(gid) ).ok().flatten().map_or( gid.to_string(), |g| g.name );


		let list: Vec<String> =

			wrong_group.iter().take(20).map( |(p, g)| format!( "{} ({})", tree.join(p).display(), name(*g) ) ).collect();


		bail!
		(
			"the group of {} path(s) was changed on the server, it must be the runtime group '{}': {}{}. A \
			 group can give one site's files to another site's runtime user. Look at them, and set the group back \
			 (chgrp)",
			wrong_group.len(),
			name(group.unwrap_or_default()),
			list.join(", "),
			if wrong_group.len() > 20 { ", …" } else { "" },
		);
	}


	let file = tree.join( FILE );

	let mut text = match fs::read_to_string( &file )
	{
		Ok( text ) => text                                                       ,
		Err(e) if e.kind() == io::ErrorKind::NotFound => String::new()           ,
		Err(e) => return Err(e).context( format!("reading {}", file.display()) ) ,
	};

	let removed = match Rules::parse( &text )
	{
		Ok ( rules ) => deleted_rules( repo, &rules, &paths )? ,
		Err( _     ) => Vec::new()                             ,
	};


	if !removed.is_empty()
	{
		text = remove_rules( &text, &removed );
	}


	let rules = match Rules::parse( &text )
	{
		Ok( rules ) => rules,

		Err(e) =>
		{
			warn!( "{}: {e:#}: modes changed on the server are not recorded until it is fixed", file.display() );

			return Ok( foreign );
		}
	};


	let (changes, inexpressible) = content_differences( tree, &rules, owned )?;

	refuse_inexpressible( tree, &inexpressible )?;

	let new = !file.exists();

	write_recorded( tree, text, &rules, changes, &removed )?;


	// A new one gets its default mode whatever the umask, or the next SYNC would record that.
	//
	if new && file.exists()
	{
		fs::set_permissions( &file, fs::Permissions::from_mode(DEFAULT_FILE) )?;
	}


	Ok( foreign )
}



/// A mode no rule can express fails: such a file appearing on the server must not pass quietly.
//
fn refuse_inexpressible( tree: &Path, inexpressible: &[(String, u32)] ) -> Result<()>
{
	if let Some( (path, mode) ) = inexpressible.first()
	{
		bail!
		(
			"{}: mode {mode:04o} was set on the server, and {FILE} can't express it (setuid, write for others, \
			 setgid on a file, or a directory its owner can't enter): refusing to record it. Look at it, and set \
			 a mode a rule can express",
			tree.join(path).display(),
		);
	}


	Ok(())
}



/// Append the recorded rules to the text of `.gitofish.yml` and write it, with the rules `removed`
/// gone. Returns the paths recorded.
//
fn write_recorded( tree: &Path, text: String, rules: &Rules, changes: Vec<(String, String)>, removed: &[String] )

	-> Result< Vec<String> >
{
	let file = tree.join( FILE );


	if changes.is_empty() && removed.is_empty()
	{
		return Ok( Vec::new() );
	}


	// A path with a literal rule of its own: that line goes, the recorded one replaces it. The rules are
	// a YAML mapping, the same key twice doesn't parse.
	//
	let replaced: Vec<String> = changes

		.iter()
		.filter( |(path, _)| rules.rules.iter().any( |r| r.literal && r.key == *path ) )
		.map( |(path, _)| path.clone() )
		.collect();


	let text = match replaced.is_empty()
	{
		true  => text                             ,
		false => remove_rules( &text, &replaced ) ,
	};

	let appended = match changes.is_empty()
	{
		true  => text                             ,
		false => append_rules( &text, &changes )? ,
	};

	// What was appended must read back as rules.
	//
	Rules::parse( &appended ).context( "the rules gitofish appended don't parse" )?;

	fs::write( &file, appended ).with_context( || format!( "writing {}", file.display() ) )?;


	for (path, rule) in &changes
	{
		warn!( "{}: changed on the server, recorded in {FILE}: {rule}", tree.join(path).display() );
	}


	for path in removed
	{
		warn!( "{}: deleted on the server, its rule removed from {FILE}", tree.join(path).display() );
	}


	Ok( changes.into_iter().map(|(p, _)| p).collect() )
}



/// Adoption of a root tree (spec §7.6 step 4): write `.gitofish.yml` from the tree's state, one exact rule
/// for every path the next commit will track whose owner, group or mode differs from the defaults. No
/// pattern, so that a path added later gets the defaults. Then check that the file reproduces the tree exactly.
///
/// An existing `.gitofish.yml` is kept, and must describe the tree. Fails, listing them, on modes no
/// rule can express.
//
pub fn adopt_rules( repo: &Repository, tree: &Path, uid: u32, gid: u32 ) -> Result<()>
{
	let file      = tree.join( FILE );
	let generated = !file.exists();


	if generated
	{
		// No pattern: each path that differs from the defaults gets its own rule, so that a file added
		// later gets the defaults (0600, 0700 when executable in git, root:root).
		//
		let rules = Rules::default();
		let ids   = Ids::resolve( &rules, uid, gid )?;

		let (changes, inexpressible) = differences( tree, &rules, &ids, to_track(repo)? )?;


		if !inexpressible.is_empty()
		{
			let list: Vec<String> =

				inexpressible.iter().map( |(p, m)| format!( "{} ({m:04o})", tree.join(p).display() ) ).collect();


			bail!
			(
				"{FILE} can't express the mode of these paths (setuid, write for others, setgid on a file, or a \
				 directory its owner can't enter): {}. Change them before adopting {}",
				list.join(", "),
				tree.display(),
			);
		}


		let mut text = format!
		(
			"# The owners and modes of {}: see the gitofish book, \"Permissions: .gitofish.yml\".\n\
			 #\n\
			 # Written by gitofish when it adopted the server's {0}: the rules below describe it as it was then.\n\
			 # A path without a rule is root:root, 0600 for a file (0700 when executable in git) and 0700 for a\n\
			 # directory.\n\
			 #\n\
			 permissions:{}\n",
			tree.display(),
			if changes.is_empty() { " {}" } else { "" },
		);


		for (path, rule) in &changes
		{
			let key = path.replace( '\\', "\\\\" ).replace( '"', "\\\"" );

			text.push_str( &format!("  \"{key}\": {rule}\n") );
		}


		Rules::parse( &text ).context( "the generated rules don't parse" )?;

		fs::write( &file, &text ).with_context( || format!( "writing {}", file.display() ) )?;
		fs::set_permissions( &file, fs::Permissions::from_mode(0o600) )?;
	}


	// The check: the rules, read back, must describe every path as it is.
	//
	let text  = fs::read_to_string( &file ).with_context( || format!( "reading {}", file.display() ) )?;
	let rules = Rules::parse( &text ).with_context( || format!( "{}", file.display() ) )?;
	let ids   = Ids::resolve( &rules, uid, gid )?;

	let (changes, inexpressible) = differences( tree, &rules, &ids, to_track(repo)? )?;


	if let Some( path ) = changes.iter().map( |(p, _)| p ).chain( inexpressible.iter().map(|(p, _)| p) ).next()
	{
		// A file generated here goes again, so that the next run generates it anew: kept, it would count
		// as the admin's own, and fail this check again (spec §6.7 E42).
		//
		if generated
		{
			fs::remove_file( &file ).with_context( || format!( "removing {}", file.display() ) )?;
		}


		let advice = match generated
		{
			true  => "It was generated, and is removed again: please report this as a bug of gitofish" ,
			false => "Fix it, or remove it to have it generated"                                       ,
		};

		bail!
		(
			"{} doesn't describe {}: '{path}' differs from its rule (and {} more). {advice}",
			file.display()                          ,
			tree.display()                          ,
			changes.len() + inexpressible.len() - 1 ,
		);
	}


	Ok(())
}



/// In a content tree, each of `paths` (files and directories the file owner owns, with the runtime
/// group) whose mode differs from what `rules` give it (spec §2.2 FIX-PERMISSIONS): the exact rule, a
/// mode only. Like [`differences`], without owners.
//
fn content_differences( tree: &Path, rules: &Rules, paths: Vec<String> ) -> Result<Differences>
{
	let mut found         = vec![false; rules.rules.len()];
	let mut changes       = Vec::new();
	let mut inexpressible = Vec::new();


	for path in paths
	{
		let Ok( meta ) = fs::symlink_metadata( tree.join(&path) )

		else
		{
			continue;
		};


		let dir      = meta.file_type().is_dir();
		let segments = path.split('/').map( String::from ).collect::<Vec<String>>();
		let mode     = rules.mode_of( &segments, &mut found ).map( |(_, m)| m );
		let actual   = meta.mode() & 0o7777;
		let exec     = actual & 0o100 != 0;

		let declared = match (dir, mode)
		{
			( true , m       ) => m.map_or( DEFAULT_DIR, dir_mode )           ,
			( false, Some(m) ) => m & 0o775                                   ,
			( false, None    ) => DEFAULT_FILE | if exec { 0o110 } else { 0 } ,
		};

		if declared == actual { continue; }

		let expressible = match dir
		{
			true  => actual & !ALLOWED == 0 && dir_mode( actual ) == actual ,
			false => actual & !0o775 == 0                                   ,
		};

		match expressible
		{
			true  => changes      .push( ( path, format!( "{actual:04o}" ) ) ) ,
			false => inexpressible.push( ( path, actual                    ) ) ,
		}
	}


	Ok( (changes, inexpressible) )
}



/// The paths the next commit tracks in every repo of the tree, from the root of the tree, and the
/// directories that hold them, submodules included: those whose modes SYNC compares with the rules.
//
pub(crate) fn paths_to_track( nodes: &[crate::submodule::Node] ) -> Result< Vec<String> >
{
	let mut paths = Vec::new();


	for node in nodes
	{
		if node.path.is_empty()
		{
			paths.extend( to_track(&node.repo)? );
			continue;
		}


		// The submodule's directory and those above it: the superproject has only its gitlink.
		//
		let mut dir = String::new();


		for component in node.path.split('/')
		{
			if !dir.is_empty() { dir.push('/') }

			dir.push_str( component );
			paths.push( dir.clone() );
		}


		paths.extend( to_track(&node.repo)?.into_iter().map(|p| format!( "{}/{p}", node.path )) );
	}


	// A git repo made in the tree is listed as `<dir>/`: SYNC refuses it when it commits (spec §6.1 E6).
	//
	paths.retain( |p| !p.ends_with('/') );
	paths.sort();
	paths.dedup();

	Ok( paths )
}


/// Paths that differ from their rules, with the exact rule for each, and paths whose mode no rule can
/// express, with their mode: see [`differences`].
//
type Differences = ( Vec<(String, String)>, Vec<(String, u32)> );


/// Compare each of `paths` (files and directories; others are skipped) with what `rules` declare for
/// it in a root tree. Returns the paths that differ, with the exact rule that would describe them, and
/// apart the paths whose mode no rule can express.
//
fn differences( tree: &Path, rules: &Rules, ids: &Ids, paths: Vec<String> ) -> Result<Differences>
{
	let mut found         = vec![false; rules.rules.len()];
	let mut changes       = Vec::new();
	let mut inexpressible = Vec::new();


	for path in paths
	{
		let Ok( meta ) = fs::symlink_metadata( tree.join(&path) )

		else
		{
			continue;
		};


		let kind = meta.file_type();

		if !kind.is_file() && !kind.is_dir() { continue }

		let segments: Vec<String> = path.split('/').map( String::from ).collect();

		let rule   = rules.mode_of( &segments, &mut found ).map( |(i, _)| &rules.rules[i] );
		let actual = meta.mode() & 0o7777;
		let exec   = actual & 0o100 != 0;

		let declared = match ( kind.is_dir(), rule.map( |r| r.mode ) )
		{
			( true , m       ) => m.map_or( ROOT_DIR, root_dir_mode )      ,
			( false, Some(m) ) => m & 0o775                                ,
			( false, None    ) => ROOT_FILE | if exec { 0o100 } else { 0 } ,
		};

		let (want_uid, want_gid) = ids.of( rule );


		if    declared == actual
		   && want_uid == Some( meta.uid() )
		   && want_gid == Some( meta.gid() )
		{
			continue;
		}


		let expressible = match kind.is_dir()
		{
			true  => actual & !ALLOWED == 0 && root_dir_mode( actual ) == actual ,
			false => actual & !0o775 == 0                                        ,
		};


		if !expressible
		{
			inexpressible.push( (path, actual) );
			continue;
		}


		changes.push( ( path, rule_text( actual, meta.uid(), meta.gid(), ids.uid, ids.gid ) ) );
	}


	Ok( (changes, inexpressible) )
}



/// The literal rules whose path `HEAD` tracks, but the next commit won't: deleted on the server. A
/// literal rule for a path that was never tracked stays: the developer's typo, which their deploy
/// reports.
//
fn deleted_rules( repo: &Repository, rules: &Rules, paths: &[String] ) -> Result< Vec<String> >
{
	let Some( head ) = repo.head().ok().and_then( |h| h.target() )

	else
	{
		return Ok( Vec::new() );
	};


	let before = tracked( repo, head )?;

	Ok( rules
		.rules
		.iter()
		.filter(|r|
		{
			   r.literal
			&& before.contains( &r.key )
			&& paths.binary_search( &r.key ).is_err()
		})
		.map(|r| r.key.clone())
		.collect())
}



/// `text` without the lines of the rules for `keys`. A rule is one line, `key: value`, the key quoted
/// or not; each line is read as YAML to compare its key.
//
fn remove_rules( text: &str, keys: &[String] ) -> String
{
	let is_removed = |line: &str|
	{
		let trimmed = line.trim();

		if trimmed.is_empty() || trimmed.starts_with('#') { return false }

		match serde_norway::from_str::<serde_norway::Mapping>( trimmed )
		{
			Ok(map) if map.len() == 1 => map.keys().any( |k| k.as_str().is_some_and( |k| keys.iter().any( |r| r == k ) ) ),
			_                         => false
		}
	};


	text.split_inclusive( '\n' ).filter( |l| !is_removed(l) ).collect()
}



/// The paths the next commit will track: those of `HEAD`, plus new files git would add, minus deleted
/// ones, with the directories that hold them. Sorted.
//
fn to_track( repo: &Repository ) -> Result< Vec<String> >
{
	// The files: those of the index (as `git add --all` would keep them: an ignored file stays tracked
	// while it is in the index), without gitlinks.
	//
	let mut files: HashSet<String> = repo

		.index()?
		.iter()
		.filter( |e| e.mode != 0o160000 )
		.filter_map( |e| String::from_utf8( e.path ).ok() )
		.collect();


	let mut options = StatusOptions::new();

	options.include_untracked( true ).recurse_untracked_dirs( true ).include_ignored( false );


	for entry in repo.statuses( Some(&mut options) )?.iter()
	{
		let Ok( path ) = entry.path()

		else
		{
			continue;
		};


		if entry.status().is_wt_deleted() { files.remove( path ); }

		if entry.status().is_wt_new()
		{
			files.insert( path.to_string() );
		}
	}


	// The directories: those that hold a file, and only those.
	//
	let mut paths: HashSet<String> = HashSet::new();


	for file in &files
	{
		let mut dir = String::new();

		for component in file.split('/')
		{
			if !dir.is_empty() { dir.push('/') }

			dir.push_str( component );
			paths.insert( dir.clone() );
		}
	}


	let mut paths: Vec<String> = paths.into_iter().collect();

	paths.sort();
	Ok( paths )
}



/// The value of a recorded rule: the mode, and the owner and group when they are not the default.
/// Names when the server has them, numeric ids otherwise.
//
fn rule_text( mode: u32, uid: u32, gid: u32, default_uid: u32, default_gid: u32 ) -> String
{
	let user  = || User::from_uid( Uid::from_raw(uid) ).ok().flatten().map_or( uid.to_string(), |u| u.name );
	let group = || Group::from_gid( Gid::from_raw(gid) ).ok().flatten().map_or( gid.to_string(), |g| g.name );

	match (uid == default_uid, gid == default_gid)
	{
		( true , true  ) => format!( "{mode:04o}"                        ) ,
		( true , false ) => format!( "{mode:04o} :{}"  , group()         ) ,
		( false, true  ) => format!( "{mode:04o} {}"   , user()          ) ,
		( false, false ) => format!( "{mode:04o} {}:{}", user(), group() ) ,
	}
}



/// `text` with the recorded rules appended under `permissions:`, as exact, double-quoted paths: they come
/// last in that block, so they win. The rest of the file stays as the developer wrote it.
///
/// At the end of the block, not of the file: `on_deploy:` may follow (spec §6.7 E59).
//
fn append_rules( text: &str, changes: &[(String, String)] ) -> Result<String>
{
	let code = |l: &str| l.split('#').next().unwrap_or_default().trim_end().to_string();

	let mut lines: Vec<String> = text.lines().map( String::from ).collect();


	// The block written empty (`permissions: {}`, as the adoption does for a tree that has only defaults).
	//
	if let Some( empty ) = lines.iter().position( |l| code(l).replace( ' ', "" ) == "permissions:{}" )
	{
		lines[empty] = "permissions:".to_string();
	}


	let header = lines.iter().position( |l| code(l) == "permissions:" );


	let Some( header ) = header

	else
	{
		if lines.iter().any( |l| !l.trim().is_empty() && !l.trim_start().starts_with('#') )
		{
			bail!( "{FILE} has no 'permissions:' block to add the rules to" );
		}


		let mut out = text.to_string();

		if !out.is_empty() && !out.ends_with( '\n' ) { out.push( '\n' ) }

		out.push_str( "permissions:\n" );
		return Ok( push_rules(out, "  ", false, changes) );
	};


	// The rules: the indented lines after the header, up to the next key of the top level.
	//
	let rules = |l: &String|
	{
		   l.trim().is_empty()
		|| l.starts_with( [' ', '\t'] )
		|| l.starts_with('#')
	};

	let next = lines.iter().skip( header + 1 ).position( |l| !rules(l) ).map_or( lines.len(), |i| header + 1 + i );


	// After the last rule: blank lines and comments of the top level before the next key are its own.
	//
	let end = lines[header + 1..next]

		.iter()
		.rposition( |l| l.starts_with( [' ', '\t'] ) && !code(l).trim().is_empty() )
		.map_or( header + 1, |i| header + 2 + i );


	// The indentation of the existing rules, or two spaces.
	//
	let indent = lines[header + 1..next]

		.iter()
		.find( |l| !l.trim().is_empty() && !l.trim_start().starts_with('#') )
		.map_or( "  ", |l| &l[..l.len() - l.trim_start().len()] )
		.to_string();


	if indent.is_empty() { bail!( "{FILE}: the 'permissions:' block is not a list of indented rules" ) }

	let before = lines[..end].iter().map( |l| format!( "{l}\n" ) ).collect::<String>();
	let after  = lines[end..].iter().map( |l| format!( "{l}\n" ) ).collect::<String>();

	Ok( push_rules( before, &indent, true, changes ) + &after )
}



/// `below`: there are rules already, keep a blank line between them and the recorded ones.
//
fn push_rules( mut out: String, indent: &str, below: bool, changes: &[(String, String)] ) -> String
{
	if below { out.push( '\n' ) }

	out.push_str( &format!("{indent}# Recorded by gitofish: changed on the server.\n") );


	for (path, rule) in changes
	{
		let key = path.replace( '\\', "\\\\" ).replace( '"', "\\\"" );

		out.push_str( &format!("{indent}\"{key}\": {rule}\n") );
	}


	out
}



/// `user`, `user:group` or `:group`: names, resolved on the server when the rules are applied.
//
fn parse_owner( who: &str ) -> Result<(Option<String>, Option<String>)>
{
	let name = |n: &str| -> Result< Option<String> >
	{
		match n
		{
			"" => Ok( None ),

			n if n.bytes().all( |b| b.is_ascii_alphanumeric() || b"_-.".contains( &b ) ) => Ok(Some( n.to_string() )),

			n => bail!( "'{n}' is not a user or group name" )
		}
	};


	let (user, group) = who.split_once(':').unwrap_or( (who, "") );
	let (user, group) = ( name( user )?, name( group )? );

	if user.is_none() && group.is_none() { bail!( "'{who}' names no user or group" ) }

	Ok( (user, group) )
}



/// The tracked paths of `commit`, and the directories that hold them, `/` between components: what
/// FIX-PERMISSIONS sets in a root tree. Submodules are not included.
//
pub fn tracked( repo: &Repository, commit: Oid ) -> Result< HashSet<String> >
{
	let mut paths = HashSet::new();


	repo.find_commit( commit )?.tree()?.walk( git2::TreeWalkMode::PreOrder, |dir, entry|
	{
		if entry.kind() != Some( git2::ObjectType::Commit )
		{
			paths.insert( format!("{dir}{}", entry.name().unwrap_or_default()) );
		}


		git2::TreeWalkResult::Ok
	})?;


	Ok( paths )
}



/// The uids and gids of a root tree: the default owner, and those the rules name, resolved once.
//
struct Ids
{
	uid   : u32                  ,
	gid   : u32                  ,
	users : HashMap<String, u32> ,
	groups: HashMap<String, u32> ,
}


/// What to do with a user or group the server doesn't have.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
enum Names
{
	/// Fail: a deploy, a SYNC, the adoption.
	//
	Strict,

	/// Leave the owner or group of the rule's paths as it is, with a warning: a restore, which must not
	/// fail on a user deleted since `old` was deployed (spec §6.7 E45).
	//
	Lenient,
}



impl Ids
{
	fn resolve( rules: &Rules, uid: u32, gid: u32 ) -> Result<Self>
	{
		Self::resolve_with( rules, uid, gid, Names::Strict )
	}



	fn resolve_with( rules: &Rules, uid: u32, gid: u32, names: Names ) -> Result<Self>
	{
		let mut ids = Self
		{
			uid                    ,
			gid                    ,
			users : HashMap::new() ,
			groups: HashMap::new() ,
		};


		for rule in &rules.rules
		{
			if let Some( name ) = &rule.owner
				&& !ids.users.contains_key( name )
			{
				let uid = match User::from_name( name )?
				{
					Some( user ) => Some( user.uid.as_raw() ),

					// A numeric id: recorded for an owner that has no name (§7.5).
					//
					None => name.parse().ok()
				};


				match (uid, names)
				{
					( Some(uid), _ ) =>
					{
						ids.users.insert( name.clone(), uid );
					}

					( None, Names::Strict ) => bail!( "'{}' in {FILE}: no user '{name}' on this server", rule.key ),

					( None, Names::Lenient ) =>
					{
						warn!( "'{}' in {FILE}: no user '{name}' on this server, its paths keep their owner", rule.key );
					}
				}
			}


			if let Some( name ) = &rule.group
				&& !ids.groups.contains_key( name )
			{
				let gid = match Group::from_name( name )?
				{
					Some( group ) => Some( group.gid.as_raw() ) ,
					None          => name.parse().ok()          ,
				};

				match (gid, names)
				{
					( Some(gid), _ ) =>
					{
						ids.groups.insert( name.clone(), gid );
					}

					( None, Names::Strict ) => bail!( "'{}' in {FILE}: no group '{name}' on this server", rule.key ),

					( None, Names::Lenient ) =>
					{
						warn!( "'{}' in {FILE}: no group '{name}' on this server, its paths keep their group", rule.key );
					}
				}
			}
		}


		Ok(ids)
	}



	/// The owner and group a path gets: its rule's, or the default.
	/// `None` for a name that didn't resolve ([`Names::Lenient`]): leave it as it is.
	//
	fn of( &self, rule: Option<&Rule> ) -> (Option<u32>, Option<u32>)
	{
		let uid = rule.and_then( |r| r.owner.as_ref() ).map_or( Some(self.uid), |n| self.users.get(n).copied() );
		let gid = rule.and_then( |r| r.group.as_ref() ).map_or( Some(self.gid), |n| self.groups.get(n).copied() );

		(uid, gid)
	}
}



/// The text of `.gitofish.yml` in `commit`, `None` when it has no such file.
//
pub(crate) fn text_of_commit( repo: &Repository, commit: Oid ) -> Result< Option<String> >
{
	let tree = repo.find_commit( commit )?.tree()?;


	let Ok( entry ) = tree.get_path( Path::new(FILE) )

	else
	{
		return Ok( None );
	};


	let blob = repo.find_blob( entry.id() ).with_context( || format!( "{FILE} in {commit} is not a file" ) )?;

	let text = std::str::from_utf8( blob.content() ).with_context( || format!( "{FILE} in {commit} is not UTF-8" ) )?;

	Ok(Some( text.to_string() ))
}



/// A path or pattern relative to the root of the tree: `/` between components, none empty, `.` or `..`.
//
pub(crate) fn parse_pattern( key: &str ) -> Result< Vec<Segment> >
{
	key.split('/')

		.map( |c| match c
		{
			""    |
			"."   |
			".." => bail!( "'{key}': paths are relative to the tree, without empty components, '.' or '..'" ),

			"**"                    => Ok( Segment::Any )                                      ,
			c if c.contains( "**" ) => bail!( "'{key}': '**' must be a whole path component" ) ,
			c                       => Ok( Segment::Glob(c.to_string()) )                      ,
		})
		.collect()
}



/// Does `pattern` match all of `path`?
//
pub(crate) fn matches( pattern: &[Segment], path: &[String] ) -> bool
{
	match ( pattern.first(), path.first() )
	{
		( None, None ) => true  ,
		( None, _    ) => false ,

		( Some(Segment::Any), _ ) =>
		{
			   matches( &pattern[1..], path )
			|| (!path.is_empty() && matches( pattern, &path[1..] ))
		}

		( Some( Segment::Glob(_) ), None ) => false,

		( Some( Segment::Glob(glob) ), Some(name) ) =>
		{
			   glob_matches( glob.as_bytes(), name.as_bytes() )
			&& matches( &pattern[1..], &path[1..] )
		}
	}
}



/// `*` and `?` within one path component.
//
fn glob_matches( glob: &[u8], name: &[u8] ) -> bool
{
	match ( glob.first(), name.first() )
	{
		( None, None ) => true,

		( Some(b'*'), _ ) =>
		{
			   glob_matches( &glob[1..], name )
			|| (!name.is_empty() && glob_matches( glob, &name[1..] ))
		}

		( Some(b'?'), Some(_) )           => glob_matches( &glob[1..], &name[1..] ) ,
		( Some(g)   , Some(n) ) if g == n => glob_matches( &glob[1..], &name[1..] ) ,
		_ => false
	}
}



struct Walk<'a>
{
	rules: &'a Rules     ,
	uid  :     u32       ,
	found:     Vec<bool> ,

	/// A root tree: the owners to set, and the paths to set them on.
	//
	ids    :     Option<Ids>     ,
	tracked: &'a HashSet<String> ,

	/// A content tree: the runtime group, given to every path the file owner owns.
	//
	group: Option<u32>,
}



impl Walk<'_>
{
	/// The entries of an open directory. `path` is the directory's path in the tree.
	//
	fn dir( &mut self, dir: &OwnedFd, path: &mut Vec<String> ) -> Result<()>
	{
		let mut names = Dir::from_fd( dir.try_clone()? )?

			.iter()
			.map( |e| e.map( |e| e.file_name().to_owned() ) )
			.collect::<Result< Vec<_>, _ >>()?;


		names.sort();


		for name in names
		{
			let bytes = name.to_bytes();

			if matches!( bytes, b"." | b".." | b".git" ) { continue }

			path.push( String::from_utf8_lossy(bytes).into_owned() );


			if     self.ids.is_some()
			   && !self.tracked.contains( &path.join("/") )
			{
				path.pop();
				continue;
			}


			self.entry( dir, &name, path ).with_context( || format!( "setting the mode of {}", path.join("/") ) )?;

			path.pop();
		}


		Ok(())
	}



	fn entry( &mut self, dir: &OwnedFd, name: &std::ffi::CStr, path: &mut Vec<String> ) -> Result<()>
	{
		let stat = fstatat( dir, name, AtFlags::AT_SYMLINK_NOFOLLOW )?;
		let rule = self.rules.mode_of( path, &mut self.found );
		let kind = SFlag::from_bits_truncate( stat.st_mode ) & SFlag::S_IFMT;


		if kind == SFlag::S_IFLNK
		{
			if let Some( (i, _) ) = rule
				&& self.rules.rules[i].literal
			{
				bail!( "'{}' in {FILE} is a symlink", self.rules.rules[i].key );
			}


			return Ok(());
		}


		// Anything not a file or a directory: left alone. In a content tree, so are the runtime user's
		// files: the file owner can't change them, and they are the runtime user's.
		//
		if    (self.ids.is_none() && stat.st_uid != self.uid)
		   || (kind != SFlag::S_IFDIR && kind != SFlag::S_IFREG)
		{
			return Ok(());
		}


		let rules = self.rules;
		let rule  = rule.map( |(i, _)| &rules.rules[i] );
		let mode  = rule.map( |r| r.mode );


		if kind == SFlag::S_IFDIR
		{
			let fd = openat
			(
				dir  ,
				name ,
				OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC ,
				Mode::empty()                                                               ,
			)?;

			let want = match self.ids
			{
				None    => mode.map_or( DEFAULT_DIR, dir_mode      ) ,
				Some(_) => mode.map_or( ROOT_DIR   , root_dir_mode ) ,
			};

			let stat = self.set_owner( &fd, rule, true, |_| want )?;


			if stat.st_mode & 0o7777 != want
			{
				set_mode( &fd, true, want )?;
			}


			return self.dir( &fd, path );
		}


		// A file may not be readable by its owner: opened as a path only (see `set_mode`).
		//
		let fd = openat
		(
			dir                                                  ,
			name                                                 ,
			OFlag::O_PATH | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC ,
			Mode::empty()                                        ,
		)?;

		let root = self.ids.is_some();


		let want = |stat: &FileStat|
		{
			let exec = stat.st_mode & 0o100 != 0;

			match (root, mode)
			{
				( _    , Some(m) ) => m & 0o775                                   ,
				( false, None    ) => DEFAULT_FILE | if exec { 0o110 } else { 0 } ,
				( true , None    ) => ROOT_FILE    | if exec { 0o100 } else { 0 } ,
			}
		};


		let stat = self.set_owner( &fd, rule, false, want )?;
		let want = want( &stat );


		if stat.st_mode & 0o7777 != want
		{
			set_mode( &fd, false, want )?;
		}


		Ok(())
	}



	/// In a root tree, give the opened path its owner and group, and return its state after. In a content
	/// tree, check that it is still the file owner's.
	///
	/// `want` gives the mode the path will get. Before the owner changes, the bits that mode doesn't give
	/// are removed: the new owner or group never has the old mode's rights, not even for a moment, nor
	/// after a crash in between (spec §6.7 E46).
	//
	fn set_owner( &self, fd: &OwnedFd, rule: Option<&Rule>, dir: bool, want: impl Fn(&FileStat) -> u32 )

		-> Result<FileStat>
	{
		let stat = fstat(fd)?;


		let Some(ids) = &self.ids

		else
		{
			let stat = owned( stat, self.uid )?;

			return match self.group
			{
				Some(gid) if stat.st_gid != gid => self.chown( fd, stat, dir, &want, self.uid, gid ),
				_ => Ok( stat )
			};
		};


		let (uid, gid) = ids.of( rule );
		let uid        = uid.unwrap_or( stat.st_uid );
		let gid        = gid.unwrap_or( stat.st_gid );


		if stat.st_uid == uid && stat.st_gid == gid
		{
			return Ok( stat );
		}


		self.chown( fd, stat, dir, &want, uid, gid )
	}



	/// Give the opened path `uid` and `gid`, after removing the bits `want` doesn't give (spec §6.7 E46).
	//
	fn chown( &self, fd: &OwnedFd, stat: FileStat, dir: bool, want: &impl Fn(&FileStat) -> u32, uid: u32, gid: u32 )

		-> Result<FileStat>
	{
		let now    = stat.st_mode & 0o7777;
		let narrow = now & want( &stat );


		if narrow != now
		{
			set_mode( fd, dir, narrow )?;
		}


		// Through the handle (AT_EMPTY_PATH): the path itself may have been swapped since.
		//
		fchownat
		(
			fd                       ,
			c""                      ,
			Some(Uid::from_raw(uid)) ,
			Some(Gid::from_raw(gid)) ,
			AtFlags::AT_EMPTY_PATH   ,
		)?;

		Ok( fstat(fd)? )
	}
}



/// Set the mode of an opened path: a directory through its handle, a file opened as a path only (it may
/// not be readable by its owner) through /proc, which acts on the opened file itself (fchmod can't use
/// such a handle).
//
fn set_mode( fd: &OwnedFd, dir: bool, mode: u32 ) -> Result<()>
{
	match dir
	{
		true  => fchmod( fd, Mode::from_bits_truncate(mode) )?                                                         ,
		false => fs::set_permissions( format!("/proc/self/fd/{}", fd.as_raw_fd()), fs::Permissions::from_mode(mode) )? ,
	}


	Ok(())
}


/// A rule's mode on a directory: read bits give search too (like chmod's `X`), the owner always has rwx
/// (gitofish has to walk it), and setgid is always set, so that new files keep the runtime group (T3).
/// One rule can so cover files and directories: `"**": "0640"` gives files 0640, directories 2750.
//
fn dir_mode( mode: u32 ) -> u32
{
	mode | ((mode & 0o444) >> 2) | 0o700 | 0o2000
}


/// A rule's mode on a directory of a root tree: as [`dir_mode`], without forcing setgid: `/etc` doesn't
/// use it. An explicit setgid in the rule stays.
//
fn root_dir_mode( mode: u32 ) -> u32
{
	mode | ((mode & 0o444) >> 2) | 0o700
}


/// The same check after opening: the path may have changed in between.
//
fn owned( stat: FileStat, uid: u32 ) -> Result<FileStat>
{
	if stat.st_uid != uid { bail!( "changed owner during the walk" ) }

	Ok( stat )
}



#[ cfg( test ) ]
//
mod tests
{
	use super::*;


	fn path( p: &str ) -> Vec<String>
	{
		p.split('/').map( String::from ).collect()
	}


	fn m( pattern: &str, p: &str ) -> bool
	{
		matches( &parse_pattern(pattern).unwrap(), &path(p) )
	}



	#[ test ]
	//
	fn patterns()
	{
		assert!(  m("uploads"   , "uploads"     ) );
		assert!( !m("uploads"   , "uploads/a"   ) );
		assert!(  m("uploads/*" , "uploads/a"   ) );
		assert!( !m("uploads/*" , "uploads/a/b" ) );
		assert!(  m("uploads/**", "uploads/a/b" ) );
		assert!(  m("uploads/**", "uploads"     ) );
		assert!(  m("**/*.sh"   , "run.sh"      ) );
		assert!(  m("**/*.sh"   , "bin/x/run.sh") );
		assert!( !m("**/*.sh"   , "bin/run.shx" ) );
		assert!(  m("a/**/c"    , "a/c"         ) );
		assert!(  m("a/**/c"    , "a/b/b/c"     ) );
		assert!(  m("?.php"     , "a.php"       ) );
		assert!( !m("?.php"     , "ab.php"      ) );
		assert!( !m("*"         , "a/b"         ) );
	}



	#[ test ]
	//
	fn bad_patterns()
	{
		for p in ["/abs", "a/../b", "./a", "a//b", "a/", "a**", "**b/c"]
		{
			assert!( parse_pattern(p).is_err(), "{p}" );
		}
	}



	#[ test ]
	//
	fn modes()
	{
		assert_eq!( dir_mode(0o640 ), 0o2750 );
		assert_eq!( dir_mode(0o2770), 0o2770 );
		assert_eq!( dir_mode(0o600 ), 0o2700 );
		assert_eq!( dir_mode(0o1775), 0o3775 );

		assert_eq!( parse_mode("0640").unwrap(), 0o640  );
		assert_eq!( parse_mode("2770").unwrap(), 0o2770 );
		assert_eq!( parse_mode("755" ).unwrap(), 0o755  );

		for bad in ["4755", "0666", "0777", "64", "0o640", "0648", "06400", ""]
		{
			assert!( parse_mode(bad).is_err(), "{bad}" );
		}
	}



	#[ test ]
	//
	fn parse_file()
	{
		let rules = Rules::parse( "permissions:\n  uploads: \"2770\"\n  \"**/*.sh\": \"0750\"\n" ).unwrap();

		assert_eq!( rules.rules.len(), 2 );
		assert!(  rules.rules[0].literal );
		assert!( !rules.rules[1].literal );


		for unquoted in [
			"uploads: 2770",
			"uploads: 0640",
			"uploads: 755",
			"uploads: 2770 # a comment: here",
		]
		{
			assert!( Rules::parse(&format!("permissions:\n  {unquoted}\n")).is_ok(), "{unquoted}" );
		}


		for misread in ["a: 0o640", "a: 0x1a0", "a: 0b111", "a: 6.4e2", "{ a: 640 }"]
		{
			assert!( Rules::parse(&format!("permissions:\n  {misread}\n")).is_err(), "{misread}" );
		}


		assert_eq!
		(
			Rules::parse( "permissions:\n  a: 2770\n"     ).unwrap() ,
			Rules::parse( "permissions:\n  a: \"2770\"\n" ).unwrap() ,
		);

		assert!( Rules::parse("permission:\n  uploads: \"2770\"\n").is_err(), "unknown key" );
	}



	#[ test ]
	//
	fn owners()
	{
		let owner_of = |value: &str|
		{
			let rules = Rules::parse( &format!("permissions:\n  a: {value}\n") )?;
			anyhow::Ok( ( rules.rules[0].mode, rules.rules[0].owner.clone(), rules.rules[0].group.clone() ) )
		};

		let s = |n: &str| Some( n.to_string() );

		assert_eq!( owner_of("0640 root:shadow"    ).unwrap(), ( 0o640 , s("root")   , s("shadow"  ) ) );
		assert_eq!( owner_of("0640 :ssl-cert"      ).unwrap(), ( 0o640 , None        , s("ssl-cert") ) );
		assert_eq!( owner_of("0600 postfix"        ).unwrap(), ( 0o600 , s("postfix"), None          ) );
		assert_eq!( owner_of("\"0640 root:shadow\"").unwrap(), ( 0o640 , s("root"   ), s("shadow")   ) );
		assert_eq!( owner_of("2770"                ).unwrap(), ( 0o2770, None        , None          ) );


		for bad in [
			"0640 root shadow",
			"0640 :",
			"0640 ro$t",
			"0640 root:sh/adow",
			"root:shadow 0640",
		]
		{
			assert!( owner_of(bad).is_err(), "{bad}" );
		}


		assert_eq!( Rules::parse(""  ).unwrap(), Rules::default() );
		assert_eq!( Rules::parse("{}").unwrap(), Rules::default() );
	}
}
