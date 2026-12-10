//! The gitofish server binary. See the library documentation and spec/ for what it does.
//
#![ deny( unsafe_code ) ]

use
{
	anyhow         :: Context as _                                   ,
	clap           :: Parser  as _                                   ,
	libgitofish    :: { run::run, transport, CliArgs, ServerConfig } ,
	nix::sys::stat :: { umask, Mode                                } ,
	std            :: { io::Write as _, process::ExitCode          } ,
};



fn main() -> ExitCode
{
	logging();

	// Created files: owner rw, group r, others nothing. With the setgid tree directory this gives the
	// runtime group read access and nothing to anyone else (spec §5.4).
	//
	umask( Mode::from_bits_truncate(0o027) );

	let args = CliArgs::parse();

	match start( args )
	{
		Ok(()) => ExitCode::SUCCESS,

		// stderr reaches the developer through gitolite: this line is all they learn about the failure,
		// so it carries the whole chain of causes.
		//
		Err(e) =>
		{
			tracing::error!( "{e:#}" );
			// A failed write is ignored: the developer may be gone (spec §6 F5).
			//
			let _ = writeln!( std::io::stderr(), "gitofish: {e:#}" );

			ExitCode::FAILURE
		}
	}
}



fn start( args: CliArgs ) -> anyhow::Result<()>
{
	// sudo keeps the caller's working directory, which the file owner may not be allowed to enter
	// (spec §91 X-8).
	//
	std::env::set_current_dir("/").context( "cd /" )?;

	libgitofish::isolate_from_git_config()?;

	let config = ServerConfig::load( &args.config )?;

	transport::register( config.remote_wrapper() )?;

	run( args, &config )
}



/// Log to the journal (spec §5.3 T2), as `gitofish`. Without a journal (tests, containers), log to
/// stderr instead.
//
fn logging()
{
	use tracing_subscriber::{ prelude::*, registry };


	match tracing_journald::layer()
	{
		Ok ( journal ) => registry().with( journal.with_syslog_identifier("gitofish".into()) )             .init() ,
		Err( _       ) => registry().with( tracing_subscriber::fmt::layer().with_writer(std::io::stderr) ) .init() ,
	}
}
