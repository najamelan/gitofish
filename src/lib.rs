//! The gitofish server binary: keeps a deployed work tree and its gitolite repo in sync.
//!
//! gitolite calls it, as the file owner, from three places (spec §2):
//!
//! - the PRE_GIT trigger, before every git operation: SYNC, so the developer never works against a
//!   stale view of the server ([`mod@sync`]);
//! - the `reference-transaction` hook, in the `prepared` state of a push to the deploy branch: DEPLOY,
//!   before the ref moves, so that a failed deploy fails the push ([`mod@deploy`]);
//! - the POST_GIT trigger, after every git operation: SYNC again, then release the lock.
//!
//! All git work in the tree is done with libgit2. The only way to the bare repos is through gitolite,
//! with gitofish's own transport ([`transport`]).
//
#![ doc  ( html_root_url = "https://docs.rs/gitofish" ) ]
#![ deny ( unsafe_code                                ) ]
#![ allow( clippy::suspicious_else_formatting         ) ]

#![ warn
(
	anonymous_parameters          ,
	missing_copy_implementations  ,
	missing_debug_implementations ,
	missing_docs                  ,
	nonstandard_style             ,
	rust_2018_idioms              ,
	single_use_lifetimes          ,
	trivial_casts                 ,
	trivial_numeric_casts         ,
	unreachable_pub               ,
	unused_extern_crates          ,
	unused_qualifications         ,
	variant_size_differences      ,
)]

/// Tell the developer, on stderr: in a gitolite operation it reaches their terminal. A write that fails
/// is ignored (spec §6 F5): once the developer pressed Ctrl-C, every write fails, and the work must go on
/// to the end (§91.4). `eprintln!` would panic.
//
macro_rules! say
{
	( $($arg:tt)* ) =>
	{{
		use std::io::Write as _;

		let _ = writeln!( std::io::stderr(), $($arg)* );
	}};
}


pub mod actions     ;
pub mod adopt       ;
pub mod apt         ;
pub mod claim       ;
pub mod cli         ;
pub mod config      ;
pub mod deploy      ;
pub mod failure     ;
pub mod hardening   ;
pub mod ignored     ;
pub mod lock        ;
pub mod permissions ;
pub mod record      ;
pub mod reported    ;
pub mod run         ;
pub mod submodule   ;
pub mod sync        ;
pub mod target      ;
pub mod transport   ;
pub mod validate    ;
pub mod watch       ;

pub use
{
	adopt  :: adopt                                                             ,
	cli    :: { CliArgs, Command, RepoArgs                                    } ,
	config :: { Identity, ServerConfig                                        } ,
	deploy :: deploy                                                            ,
	sync   :: { sync, sync_locked, sync_with, Relation, RepoSync, SyncOutcome } ,
	target :: Target                                                            ,
};


/// The name of the tree's remote that points to its gitolite repo, also in submodules.
//
pub const REMOTE: &str = "gitolite";


/// Make libgit2 read no git configuration but the repos' own: not the system's (`/etc/gitconfig`),
/// not a global or XDG one. What gitofish commits and checks out must not depend on settings an admin
/// made for other purposes (spec §5.3 T8 already gives the file owner no `.gitconfig`). It also keeps
/// the tests independent of the developer's own configuration.
///
/// Call once, at the start, before any repo is opened: libgit2's options are global to the process.
///
/// # Why this needs `unsafe`
///
/// One of the two `unsafe` blocks of gitofish (see CONTRIBUTING.md, "Unsafe code").
///
/// libgit2 keeps the directories where it looks for configuration in global variables of its C code,
/// shared by the whole process, without a lock. [`git2::opts::set_search_path`] writes them; opening a
/// repo reads them. A write while another thread reads is a data race: undefined behaviour, which Rust
/// can't rule out across the C boundary. So git2 marks `set_search_path` `unsafe`: the caller promises
/// that no other thread uses libgit2 meanwhile.
///
/// The promise holds:
/// - `main` calls this first, before it opens a repo and before it starts a thread. gitofish's only
///   threads read a child's output, later.
/// - The tests call it once per test binary, in the `OnceLock` of `served()` in `tests/common`, which
///   every test reaches (through `Fixture::new`) before it uses libgit2. A test that used libgit2
///   without the fixture, alongside the first one that sets it up, would break the promise.
///
/// There is no safe way to the same result:
/// - libgit2 reads `GIT_CONFIG_NOSYSTEM` and `GIT_CONFIG_GLOBAL` only for a repo opened "from the
///   environment", which also takes `GIT_DIR` and the like from it, and it reads the XDG file
///   regardless. Setting variables in the process is `unsafe` too (`std::env::set_var`, Rust 2024), for
///   the same reason.
/// - git2 has no way to open a repo with its own configuration only.
//
pub fn isolate_from_git_config() -> anyhow::Result<()>
{
	use anyhow :: Context as _                           ;
	use git2   :: { opts::set_search_path, ConfigLevel } ;


	for level in [
		ConfigLevel::System,
		ConfigLevel::XDG,
		ConfigLevel::Global,
		ConfigLevel::ProgramData,
	]
	{
		// SAFETY: no other thread uses libgit2 meanwhile: see "Why this needs `unsafe`" above.
		//
		#[ allow( unsafe_code ) ]
		//
		unsafe {
			set_search_path( level, "" )

		}.context( "isolating libgit2 from the git configuration" )?;
	}


	Ok(())
}



// External dependencies
//
mod import
{
	pub(crate) use
	{
		anyhow :: { anyhow, bail, Context as _, Result                    } ,
		serde  :: Deserialize                                               ,
		std    :: { collections::HashSet, fs, io, path::{ Path, PathBuf } } ,

		git2 :: { build::CheckoutBuilder, BranchType, ConfigLevel, Direction, Index, IndexAddOption, IndexEntry  } ,
		git2 :: { Oid, PushOptions, RemoteCallbacks, Repository, RepositoryInitOptions, Signature, StatusOptions } ,

		tracing :: { debug, info, warn } ,
	};
}
