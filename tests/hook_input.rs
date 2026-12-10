//! Parsing the `reference-transaction` hook's input: `<old> <new> <ref>` per line.
//
use
{
	git2              :: Oid                                              ,
	libgitofish       :: { run::deploy_branch_update, transport, Target } ,
	pretty_assertions :: assert_eq                                        ,
};


const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";
const Z: &str = "0000000000000000000000000000000000000000";


fn target() -> Target
{
	Target
	{
		name          : "website"                       .into()      ,
		tree          : "/srv/gitofish/website"         .into()      ,
		git_dir       : "/var/lib/gitofish/website.git" .into()      ,
		branch        : "deploy"                        .into()      ,
		runtime_group : None                                         ,
		remove_dot_git: false                                        ,
		remote_url    : transport::url( "website" )                  ,
		lock          : "/var/lib/gitofish/website.lock".into()      ,
		lock_timeout  : std::time::Duration::from_secs(600)          ,
		claims        : "/var/lib/gitofish/claims".into()            ,
		owner         : libgitofish::permissions::TreeOwner::Content ,
	}
}



fn parse( input: &str ) -> anyhow::Result< Option<(Oid, Oid)> >
{
	deploy_branch_update( &target(), input.as_bytes() )
}


#[ test ]
//
fn finds_the_deploy_branch_among_others()
{
	let input = format!( "{A} {B} refs/heads/feature\n{A} {B} refs/heads/deploy\n{Z} {A} refs/tags/v1\n" );

	assert_eq!( parse(&input).expect("parse"), Some(( Oid::from_str(A).unwrap(), Oid::from_str(B).unwrap() )) );
}


#[ test ]
//
fn first_push_has_a_zero_old()
{
	let input = format!( "{Z} {A} refs/heads/deploy\n" );

	assert_eq!( parse(&input).expect("parse"), Some(( Oid::ZERO_SHA1, Oid::from_str(A).unwrap() )) );
}


#[ test ]
//
fn other_branches_only_mean_no_deploy()
{
	assert_eq!( parse(&format!("{A} {B} refs/heads/deployed\n")).expect("parse"), None );
	assert_eq!( parse("").expect("parse"), None );
}


#[ test ]
//
fn refuses_deleting_the_deploy_branch()
{
	assert!( parse(&format!("{A} {Z} refs/heads/deploy\n")).is_err() );
}


#[ test ]
//
fn refuses_malformed_input()
{
	assert!( parse("garbage\n").is_err()                                );
	assert!( parse(&format!("{A} {B} refs/heads/deploy x\n" )).is_err() );
	assert!( parse(&format!("nothex {B} refs/heads/deploy\n")).is_err() );
}
