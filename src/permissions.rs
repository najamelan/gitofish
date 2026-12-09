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
//
use crate::import::*;



use
{
	nix :: { dir::Dir, fcntl::{ openat, AtFlags, OFlag }                                   } ,
	nix :: { sys::stat::{ fchmod, fstat, fstatat, FileStat, Mode, SFlag }, unistd::geteuid } ,
};



use std::{ os::fd::{ AsRawFd, OwnedFd }, os::unix::fs::PermissionsExt };


/// The per-repo settings file, at the root of the superproject.
//
pub const FILE: &str = ".gitofish.yml";


/// Mode of directories without a rule (T3): setgid, so new files keep the runtime group.
//
const DEFAULT_DIR: u32 = 0o2750;


/// Mode of files without a rule (T3); with git's executable bit: `0750`.
//
const DEFAULT_FILE: u32 = 0o640;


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
}



#[ derive( Debug, Clone, PartialEq, Eq ) ]
//
enum Segment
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
		let tree = repo.find_commit( commit )?.tree()?;


		let Ok( entry ) = tree.get_path( Path::new(FILE) )

		else
		{
			return Ok( Self::default() );
		};


		let blob = repo.find_blob( entry.id() ).with_context( || format!( "{FILE} in {commit} is not a file" ) )?;


		let text =

			std::str::from_utf8( blob.content() ).with_context( || format!( "{FILE} in {commit} is not UTF-8" ) )?;


		Self::parse( text ).with_context( || format!( "{FILE} in {commit}" ) )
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
		let plain     = plain_numbers( text );
		let mut rules = Vec::new();


		for (key, value) in settings.permissions
		{
			let serde_norway::Value::String(key) = key

			else
			{
				bail!( "a permissions key is not a string: {key:?}" )
			};


			// Unquoted, `0640` is a string to YAML, but `2770` is a number. Either way, the digits are the
			// mode, read as octal.
			//
			let mode = match &value
			{
				serde_norway::Value::String( mode ) => mode.clone(),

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


			let mode = parse_mode( &mode ).with_context( || format!( "the mode of '{key}'" ) )?;

			let pattern = parse_pattern( &key )?;
			let literal = !key.contains( ['*', '?'] );

			rules.push( Rule { key, pattern, literal, mode } );
		}


		Ok( Self { rules } )
	}



	/// Set the mode of every file and directory the file owner owns in `tree`, submodules included. The
	/// root of the tree is left as it is: an admin may have created it (CREATE step 1).
	//
	pub fn apply( &self, tree: &Path ) -> Result<()>
	{
		let root = fs::File::open( tree ).with_context( || format!( "opening {}", tree.display() ) )?;

		let mut walk = Walk
		{
			rules: self                          ,
			uid  : geteuid().as_raw()            ,
			found: vec![false; self.rules.len()] ,
		};

		walk.dir( &OwnedFd::from( root ), &mut Vec::new() )?;


		for (rule, found) in self.rules.iter().zip( walk.found )
		{
			if rule.literal && !found { bail!( "'{}' in {FILE} doesn't exist in the tree", rule.key ); }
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
fn plain_numbers( text: &str ) -> std::collections::HashSet<String>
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



/// A path or pattern relative to the root of the tree: `/` between components, none empty, `.` or `..`.
//
fn parse_pattern( key: &str ) -> Result< Vec<Segment> >
{
	key.split('/')

		.map( |c| match c
		{
			""    |
			"."   |
			".." => bail!( "'{key}': paths are relative to the tree, without empty components, '.' or '..'" ),

			"**"                    => Ok( Segment::Any )                                      ,
			c if c.contains( "**" ) => bail!( "'{key}': '**' must be a whole path component" ) ,
			c                       => Ok( Segment::Glob( c.to_string() ) )                    ,
		})
		.collect()
}



/// Does `pattern` match all of `path`?
//
fn matches( pattern: &[Segment], path: &[String] ) -> bool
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

			path.push( String::from_utf8_lossy( bytes ).into_owned() );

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


		// The runtime user's files, and anything not a file or a directory: left alone.
		//
		if    stat.st_uid != self.uid
		   || (kind != SFlag::S_IFDIR && kind != SFlag::S_IFREG)
		{
			return Ok(());
		}


		let rule = rule.map( |(_, mode)| mode );


		if kind == SFlag::S_IFDIR
		{
			let fd = openat
			(
				dir  ,
				name ,
				OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC ,
				Mode::empty()                                                               ,
			)?;

			let stat = owned( fstat( &fd )?, self.uid )?;
			let want = rule.map_or( DEFAULT_DIR, dir_mode );


			if stat.st_mode & 0o7777 != want
			{
				fchmod( &fd, Mode::from_bits_truncate(want) )?;
			}


			return self.dir( &fd, path );
		}


		// A file may not be readable by its owner: open it as a path only, and change its mode through
		// /proc, which acts on the opened file itself (fchmod can't use such a handle).
		//
		let fd = openat
		(
			dir                                                  ,
			name                                                 ,
			OFlag::O_PATH | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC ,
			Mode::empty()                                        ,
		)?;

		let stat = owned( fstat( &fd )?, self.uid )?;
		let exec = if stat.st_mode & 0o100 != 0 { 0o110 } else { 0 };
		let want = rule.map_or( DEFAULT_FILE | exec, |m| m & 0o775 );


		if stat.st_mode & 0o7777 != want
		{
			fs::set_permissions( format!( "/proc/self/fd/{}", fd.as_raw_fd() ), fs::Permissions::from_mode(want) )?;
		}


		Ok(())
	}
}



/// A rule's mode on a directory: read bits give search too (like chmod's `X`), the owner always has rwx
/// (gitofish has to walk it), and setgid is always set, so that new files keep the runtime group (T3).
/// One rule can so cover files and directories: `"**": "0640"` gives files 0640, directories 2750.
//
fn dir_mode( mode: u32 ) -> u32
{
	mode | ((mode & 0o444) >> 2) | 0o700 | 0o2000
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
		matches( &parse_pattern( pattern ).unwrap(), &path(p) )
	}



	#[ test ]
	//
	fn patterns()
	{
		assert!( m( "uploads", "uploads" )         );
		assert!( !m( "uploads", "uploads/a" )      );
		assert!( m( "uploads/*", "uploads/a" )     );
		assert!( !m( "uploads/*", "uploads/a/b" )  );
		assert!( m( "uploads/**", "uploads/a/b"  ) );
		assert!( m( "uploads/**", "uploads"      ) );
		assert!( m( "**/*.sh"   , "run.sh"       ) );
		assert!( m( "**/*.sh"   , "bin/x/run.sh" ) );
		assert!( !m( "**/*.sh", "bin/run.shx" )    );
		assert!( m( "a/**/c", "a/c"     )          );
		assert!( m( "a/**/c", "a/b/b/c" )          );
		assert!( m( "?.php" , "a.php"   )          );
		assert!( !m( "?.php", "ab.php" )           );
		assert!( !m( "*"    , "a/b"    )           );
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
		assert_eq!( dir_mode( 0o640  ), 0o2750 );
		assert_eq!( dir_mode( 0o2770 ), 0o2770 );
		assert_eq!( dir_mode( 0o600  ), 0o2700 );
		assert_eq!( dir_mode( 0o1775 ), 0o3775 );

		assert_eq!( parse_mode( "0640" ).unwrap(), 0o640  );
		assert_eq!( parse_mode( "2770" ).unwrap(), 0o2770 );
		assert_eq!( parse_mode( "755"  ).unwrap(), 0o755  );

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
		assert!( rules.rules[0].literal );
		assert!( !rules.rules[1].literal );


		for unquoted in [
			"uploads: 2770",
			"uploads: 0640",
			"uploads: 755",
			"uploads: 2770 # a comment: here",
		]
		{
			assert!( Rules::parse( &format!( "permissions:\n  {unquoted}\n" ) ).is_ok(), "{unquoted}" );
		}


		for misread in ["a: 0o640", "a: 0x1a0", "a: 0b111", "a: 6.4e2", "{ a: 640 }"]
		{
			assert!( Rules::parse( &format!( "permissions:\n  {misread}\n" ) ).is_err(), "{misread}" );
		}


		assert_eq!
		(
			Rules::parse( "permissions:\n  a: 2770\n"     ).unwrap() ,
			Rules::parse( "permissions:\n  a: \"2770\"\n" ).unwrap() ,
		);

		assert!( Rules::parse( "permission:\n  uploads: \"2770\"\n" ).is_err(), "unknown key" );
		assert_eq!( Rules::parse("").unwrap(), Rules::default() );
		assert_eq!( Rules::parse( "{}" ).unwrap(), Rules::default() );
	}
}
