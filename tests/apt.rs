//! The commit message of apt's hooks (spec §7.8). The hooks themselves need apt and root: L3.
//
use
{
	libgitofish::apt  :: { message, parse_packages, Packages } ,
	pretty_assertions :: assert_eq                             ,
};


fn packages( list: &[(&str, &str)] ) -> Packages
{
	list.iter().map( |(n, v)| ( n.to_string(), v.to_string() ) ).collect()
}


#[ test ]
//
fn dpkg_query_output()
{
	let text = "installed\tnginx\t1.26.3-3\nconfig-files\tapache2\t2.4.62-1\nnot-installed\tfoo\t\ninstalled\tlibc6:amd64\t2.41-6\n";

	assert_eq!( parse_packages(text), packages( &[("libc6:amd64", "2.41-6"), ("nginx", "1.26.3-3")] ) );
}


#[ test ]
//
fn short_message()
{
	let before = packages( &[ ( "apache2", "2.4.62-1" ), ("openssl", "3.5.1-1"), ("zlib", "1") ] ) ;
	let after  = packages( &[ ( "nginx"  , "1.26.3-3" ), ("openssl", "3.5.4-1"), ("zlib", "1") ] ) ;

	assert_eq!
	(
		message( &before, &after )                                                           ,
		"apt: installed nginx 1.26.3-3, upgraded openssl 3.5.1-1 → 3.5.4-1, removed apache2" ,
	);
}


#[ test ]
//
fn long_message()
{
	let before = packages( &[("a", "1"), ("b", "1"), ("c", "1"), ("d", "1")] );
	let after  = packages( &[("a", "2"), ("b", "2"), ("c", "2"), ("e", "1")] );

	assert_eq!
	(
		message( &before, &after ),
		"apt: installed 1, upgraded 3, removed 1 packages\n\ninstalled e 1\nupgraded a 1 → 2\nupgraded b 1 → 2\nupgraded c 1 → 2\nremoved d\n",
	);
}


#[ test ]
//
fn nothing_changed()
{
	let list = packages( &[("a", "1")] );

	assert_eq!( message( &list, &list ), "apt: no package changed" );
}
