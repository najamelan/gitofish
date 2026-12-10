//! Validation of a root tree before a deploy goes live (spec §7.7): a broken `sudoers` takes away
//! `sudo`, a broken `sshd_config` takes away ssh at sshd's next restart.
//!
//! The validators are built in: a push can't turn them off. Each runs on the deployed files in place,
//! because both programs read their includes by absolute path, and only when its program is installed
//! and its file is in the tree.
//
use crate::import :: *                  ;
use std::process  :: { Command, Stdio } ;


/// A built-in validator.
//
#[ derive( Debug, Clone, Copy, PartialEq, Eq ) ]
//
pub struct Validator
{
	/// Its name, in messages.
	//
	pub name: &'static str,

	/// Where its program may be installed, tried in order. Fixed paths, not `PATH`.
	//
	pub programs: &'static [&'static str],

	/// The file it checks, relative to the tree.
	//
	pub file: &'static str,

	/// The arguments before the file's path.
	//
	pub args: &'static [&'static str],
}



/// The validators of a root tree.
//
pub const ROOT_TREE: &[Validator] = &[
	Validator
	{
		name    : "sudoers"                                ,
		programs: &["/usr/sbin/visudo", "/usr/bin/visudo"] ,
		file    : "sudoers"                                ,
		args    : &["--check", "--file"]                   ,
	},
	Validator
	{
		name    : "sshd"                               ,
		programs: &["/usr/sbin/sshd", "/usr/bin/sshd"] ,
		file    : "ssh/sshd_config"                    ,
		args    : &["-t", "-f"]                        ,
	},
];



/// Run every validator that applies to `tree`. The first that fails fails the deploy, with its output.
//
pub fn validate( tree: &Path, validators: &[Validator] ) -> Result<()>
{
	for v in validators
	{
		let file = tree.join( v.file );

		if !file.exists() { continue }


		let Some( program ) = v.programs.iter().map( Path::new ).find( |p| p.exists() )

		else
		{
			debug!( "validator {}: not installed, skipped", v.name );
			continue;
		};


		let output = Command::new( program )

			.args        (  v.args        )
			.arg         ( &file          )
			.stdin       (  Stdio::null() )
			.output      ()
			.with_context( || format!( "running the {} validator {}", v.name, program.display() ) )?;


		if !output.status.success()
		{
			let text = format!( "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr) );

			bail!
			(
				"the {} validator rejected {} ({} {}): {}" ,
				v.name                                     ,
				file.display()                             ,
				program.display()                          ,
				output.status                              ,
				text.trim()                                ,
			);
		}


		debug!( "validator {}: {} is valid", v.name, file.display() );
	}


	Ok(())
}
