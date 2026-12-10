//! Claims (spec §2.2 DEPLOY 2, Q65): a repo is checked out in one place only.
//!
//! Two checkouts of one repo, two sites using the same submodule repo, or a deployed repo also used as
//! a submodule, would both push their server commits to the same deploy branch, and force-push over
//! each other's (P3). A site that needs the same code twice uses two repos.
//!
//! The claim of a repo is the file `<git_dirs>/claims/<repo>`, holding the place it is checked out:
//! `website` for the superproject of the tree `website`, `website/css` for its submodule named `css`
//! (by name, not path: moving a submodule keeps its claim). The file is created with `O_EXCL`, so two
//! deploys can't both claim a repo. A claim stays until its submodule is removed; to move a repo to
//! another tree, the admin deletes the claim.
//
use crate::import     :: *                                 ;
use std::os::unix::fs :: { DirBuilderExt, OpenOptionsExt } ;



/// Claim `repo` for `place`. Fine when it is claimed for `place` already.
//
pub fn claim( dir: &Path, repo: &str, place: &str ) -> Result<()>
{
	fs::DirBuilder::new()

		.recursive   ( true  )
		.mode        ( 0o700 )
		.create      ( dir   )
		.with_context( || format!( "creating {}", dir.display() ) )?;


	let path = dir.join( repo );

	match fs::OpenOptions::new().write( true ).create_new( true ).mode( 0o600 ).open( &path )
	{
		Ok( mut file ) =>
		{
			use std::io::Write;


			writeln!( file, "{place}" )

				.and_then( |()| file.sync_data() )
				.with_context( || format!( "writing {}", path.display() ) )?;


			info!( "claimed the repo '{repo}' for {place}" );

			Ok(())
		}

		Err(e) if e.kind() == io::ErrorKind::AlreadyExists =>
		{
			let holder = holder( &path )?;


			if holder == place
			{
				return Ok(());
			}


			bail!
			(
				"the repo '{repo}' is checked out at '{holder}' already: a repo is checked out in one place only, use \
				 another repo for '{place}' (or, if '{holder}' is gone, delete {})",
				path.display(),
			)
		}

		Err(e) => Err(e).context( format!("creating {}", path.display()) )
	}
}



/// Release the claim of `repo` when `place` holds it.
//
pub fn release( dir: &Path, repo: &str, place: &str ) -> Result<()>
{
	let path = dir.join( repo );


	match holder( &path )
	{
		Ok( holder ) if holder == place =>
		{
			fs::remove_file( &path ).with_context( || format!( "removing {}", path.display() ) )?;
			info!( "released the repo '{repo}' from {place}" );
		}

		Ok ( holder ) => warn!( "not releasing the repo '{repo}' for {place}: it is claimed by {holder}" ) ,
		Err( _      ) => debug!( "no claim of the repo '{repo}' to release" )                              ,
	}


	Ok(())
}



fn holder( path: &Path ) -> Result<String>
{
	Ok( fs::read_to_string(path).with_context(|| format!( "reading {}", path.display() ))?.trim().to_string() )
}
