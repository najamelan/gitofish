//! The command line, with the arguments exactly as the installed triggers and hook pass them
//! (installer/files/gitolite/): unset gitolite options arrive as empty strings.
//
use
{
	clap              :: Parser as _                    ,
	libgitofish       :: { CliArgs, Command, RepoArgs } ,
	pretty_assertions :: assert_eq                      ,
};


/// The repo arguments of the triggers: `GTF_*` options, some of them unset.
//
const REPO: &[&str] = &[
	"--repo",
	"website",
	"--tree",
	"/srv/gitofish/website",
	"--git-dir",
	"",
	"--branch",
	"",
	"--runtime-group",
	"www-data",
	"--remove-dot-git",
	"",
];


fn parse( command: &[&str], extra: &[&str] ) -> CliArgs
{
	let args = [&["gitofish"], command, REPO, extra].concat();

	CliArgs::try_parse_from( args ).expect( "parse" )
}



fn repo_of( args: &CliArgs ) -> &RepoArgs
{
	match &args.command
	{
		Command::PreGit    { repo, .. }  |
		Command::Deploy    { repo, .. }  |
		Command::Committed { repo, .. }  |
		Command::Adopt     { repo     }  |
		Command::Recover   { repo     }  |
		Command::Apt       { repo, .. }  |
		Command::Commit    { repo, .. }  |
		Command::Watch     { repo     }  |
		Command::PostGit   { repo, .. } => repo
	}
}



#[ test ]
//
fn pre_git_as_the_trigger_calls_it()
{
	let args = parse
	(
		&["pre-git"],
		&[
			"--user",
			"admin",
			"--access",
			"W",
			"--verb",
			"git-receive-pack",
			"--transaction",
			"1234",
		],
	);

	let repo = repo_of( &args );

	assert_eq!( repo.repo         , "website"  );
	assert_eq!( repo.git_dir      , ""         );
	assert_eq!( repo.runtime_group, "www-data" );
	assert!( !repo.remove_dot_git );
	assert_eq!( args.config.to_str(), Some("/etc/gitofish/gitofish.yml") );
}



#[ test ]
//
fn deploy_and_post_git_as_the_hooks_call_them()
{
	parse( &[ "deploy"   ], &[ "--user"       , "admin", "--transaction", "1234" ] );
	parse( &[ "post-git" ], &[ "--transaction", "1234"                           ] );
}



/// The installer's commit of its own changes to `/etc` (spec §3.6).
//
#[ test ]
//
fn commit_as_the_installer_calls_it()
{
	let args = parse( &["commit"], &["--message", "gitofish installer: v1"] );


	let Command::Commit { message, .. } = &args.command

	else
	{
		panic!( "{:?}", args.command )
	};


	assert_eq!( message, "gitofish installer: v1" );
}



/// An admin at the console, after a crash (spec §6.7 E50).
//
#[ test ]
//
fn recover_as_the_book_says()
{
	let args = parse( &["recover"], &[] );

	assert!( matches!(args.command, Command::Recover { .. }), "{:?}", args.command );
}



#[ test ]
//
fn remove_dot_git_values()
{
	for (value, expected) in [("true", true), ("1", true), ("false", false), ("", false)]
	{
		let mut args = [&["gitofish", "post-git", "--transaction", "1"], REPO].concat();

		let last   = args.len() - 1;
		args[last] = value;

		let parsed = CliArgs::try_parse_from( args ).expect( "parse" );

		assert_eq!( repo_of(&parsed).remove_dot_git, expected, "--remove-dot-git '{value}'" );
	}


	let mut args = [&["gitofish", "post-git", "--transaction", "1"], REPO].concat();
	let last     = args.len() - 1;

	args[last] = "maybe";

	assert!( CliArgs::try_parse_from(args).is_err() );
}
