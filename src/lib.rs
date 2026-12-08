#![ cfg_attr( nightly, feature(doc_cfg)                  ) ]
#![ doc = include_str!( "../README.md" )                   ]
#![ doc     ( html_root_url = "https://docs.rs/gitofish" ) ]
#![ forbid  ( unsafe_code                                ) ]
#![ allow   ( clippy::suspicious_else_formatting         ) ]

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

#![ allow( unused_imports, dead_code, missing_docs ) ]

pub mod cli_arg ;
pub mod git     ;
pub mod task    ;

pub use cli_arg::*;



// External dependencies
//
mod import
{
	pub(crate) use
	{
		anyhow          :: { anyhow, Context as _                                                          } ,
		clap            :: { crate_version, Parser as ClapParser, Subcommand                               } ,
		config_crate    :: { Config as ConfigCrate, ConfigError                                            } ,
		git2            :: Repository                                                                        ,
		git_version     :: git_version                                                                       ,
		once_cell::sync :: Lazy                                                                              ,
		serde           :: Deserialize                                                                       ,
		std             :: { ffi::OsString, path::{ Path, PathBuf }, process::Command, sync::mpsc::channel } ,
		tracing         :: { debug, error, error_span, info, span, trace, warn                             } ,
	};


	#[ cfg( test ) ]
	//
	pub(crate) use pretty_assertions::assert_eq;
}
