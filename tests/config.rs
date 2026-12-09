//! The server configuration (`/etc/gitofish/gitofish.yml`) and what a target takes from it.
//
use
{
	libgitofish       :: { RepoArgs, ServerConfig, Target } ,
	pretty_assertions :: assert_eq                          ,
	std               :: fs                                 ,
};


const BASE: &str = "gitolite_dir: /usr/local/lib/gitolite\ngitofish_dir: /usr/local/lib/gitofish\nhosting_user: gitcontent\nfile_owner: content\ngit_dirs: /var/lib/gitofish\nidentity:\n  name: content\n  email: content@host\n";


fn load( extra: &str ) -> anyhow::Result<ServerConfig>
{
	let dir  = tempfile::tempdir().expect( "temp dir" );
	let path = dir.path().join( "gitofish.yml" );

	fs::write( &path, format!( "{BASE}{extra}" ) ).expect( "write" );

	ServerConfig::load( &path )
}


fn args( branch: &str ) -> RepoArgs
{
	RepoArgs
	{
		repo          : "website"               .into() ,
		tree          : "/srv/gitofish/website" .into() ,
		git_dir       : String::new()                   ,
		branch        : branch     .into()              ,
		runtime_group : "www-data" .into()              ,
		remove_dot_git: false                           ,
	}
}


/// The instance's default branch (Q66): `deploy` unless configured, used when the repo has no
/// GTF_BRANCH, overridden by GTF_BRANCH.
//
#[ test ]
//
fn default_branch()
{
	let plain = load( ""               ).expect( "load" ) ;
	let live  = load( "branch: live\n" ).expect( "load" ) ;

	assert_eq!( plain.branch, "deploy" );
	assert_eq!( Target::from_args( &args( ""      ), &plain ).expect( "target" ).branch, "deploy" );
	assert_eq!( Target::from_args( &args( ""      ), &live  ).expect( "target" ).branch, "live"   );
	assert_eq!( Target::from_args( &args( "stage" ), &live  ).expect( "target" ).branch, "stage"  );
}


/// Unknown keys are an error: a typo must not fall back to a default silently.
//
#[ test ]
//
fn unknown_key()
{
	assert!( load( "brnach: live\n" ).is_err() );
}
