"""
Turn the installer's YAML configuration into fish variables (spec §3.2).

Why Python: fish cannot parse YAML, and the configuration is YAML (decision Q49). This is
the only non-fish part of the installer. It runs on the dev machine, validates everything
it can before anything is sent to the server, applies the defaults, and prints a fish file
of `set --global gtf_…` lines. Everything after that is fish.

Lists of repos and admins become parallel fish lists: `gtf_repo_name[i]` belongs with
`gtf_repo_tree[i]`, and so on.

Usage: python3 -I config.py <config.yml>   (prints the fish file on stdout, errors on stderr)
"""

import fnmatch
import os
import re
import sys

import yaml


# Groups that must never be used as a runtime group: membership in any of them is a path to
# root or to other users' data (spec §5.4). The root helper on the server checks the same list.
#
DENIED_GROUPS = [ "root", "sudo", "wheel", "adm", "admin", "shadow", "disk", "kmem", "tty",
                  "docker", "lxd", "libvirt", "kvm", "systemd-journal", "staff", "src", "operator" ]

NAME_RE = re.compile( r"^[a-z_][a-z0-9_-]{0,31}$"        )   # user and group names (shadow-utils)
REPO_RE = re.compile( r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$" )   # no slashes: one level of repos only for now


class ConfigError( Exception ):
	pass


def fail( msg ):
	raise ConfigError( msg )


def get( d, key, default, kind, where ):
	"""Read an optional key and check its type."""

	if d is None or key not in d or d[key] is None:
		return default

	value = d[key]

	if not isinstance( value, kind ):
		fail( f"{where}.{key}: expected {kind.__name__}, got {type(value).__name__}" )

	return value


def name( value, where ):
	if not NAME_RE.match( value ):
		fail( f"{where}: '{value}' is not a valid user or group name" )
	return value


def abspath( value, where ):
	if not value.startswith( "/" ) or "/../" in value + "/" :
		fail( f"{where}: '{value}' must be an absolute path without '..'" )
	return value.rstrip( "/" ) or "/"


def fish_quote( value ):
	"""Quote a string for fish: single quotes, with \\ and ' escaped."""

	return "'" + str( value ).replace( "\\", "\\\\" ).replace( "'", "\\'" ) + "'"


def convert( path ):

	base = os.path.dirname( os.path.abspath( path ) )

	def local_file( value, where ):
		"""A file on the dev machine; relative paths are relative to the configuration file."""

		p = os.path.normpath( os.path.join( base, os.path.expanduser( value ) ) )

		if not os.path.isfile( p ):
			fail( f"{where}: file not found: {p}" )

		return p


	with open( path ) as f:
		cfg = yaml.safe_load( f ) or {}

	if not isinstance( cfg, dict ):
		fail( "the configuration must be a mapping" )

	known = { "server", "binary", "paths", "groups", "runtime_groups", "content" }
	unknown = set( cfg ) - known

	if unknown:
		fail( f"unknown top level keys: {', '.join( sorted( unknown ) )}" )

	out = {}


	# server: how to reach it. host_name empty means: ask the server for its hostname.
	#
	server = get( cfg, "server", {}, dict, "config" )
	out["ssh_host"  ] = get( server, "host"     , None, str, "server" ) or fail( "server.host is required" )
	out["ssh_config"] = local_file( server["ssh_config"], "server.ssh_config" ) if server.get( "ssh_config" ) else ""
	out["host_name" ] = get( server, "host_name", "", str, "server" )


	# binary: the gitofish server binary. Empty means: install the placeholder that refuses
	# every operation (fail closed, P6), until the Rust binary exists.
	#
	out["binary"] = local_file( cfg["binary"], "binary" ) if cfg.get( "binary" ) else ""


	# paths: defaults from spec §3.2 and §5.4.
	#
	paths = get( cfg, "paths", {}, dict, "config" )

	for key, default in [ ( "gitolite", "/usr/local/lib/gitolite" ),
	                      ( "gitofish", "/usr/local/lib/gitofish" ),
	                      ( "bin"     , "/usr/local/bin"          ),
	                      ( "git_dirs", "/var/lib/gitofish"       ),
	                      ( "trees"   , "/srv/gitofish"           ) ]:

		out[f"path_{key}"] = abspath( get( paths, key, default, str, "paths" ), f"paths.{key}" )


	groups = get( cfg, "groups", {}, dict, "config" )
	out["group_gitolite"] = name( get( groups, "gitolite", "gitolite", str, "groups" ), "groups.gitolite" )
	out["group_gitofish"] = name( get( groups, "gitofish", "gitofish", str, "groups" ), "groups.gitofish" )


	# runtime_groups: the allowlist of groups the file owner may join (spec §5.4, Q56).
	# Exact names or glob patterns.
	#
	allow = get( cfg, "runtime_groups", [ "www-data", "web-*" ], list, "config" )

	for g in allow:
		if not isinstance( g, str ) or not g:
			fail( "runtime_groups: entries must be non empty strings" )

	out["runtime_groups"] = allow


	# The content module (the only module of phase 1). Absent means: not installed.
	#
	content = get( cfg, "content", None, dict, "config" )
	out["content"] = "true" if content is not None else "false"

	if content is not None:
		out.update( convert_content( content, out, allow, local_file ) )

	return out


def branch_name( branch, where ):
	"""A branch name gitofish accepts: no option-like or path-escaping names."""

	if not re.match( r"^[A-Za-z0-9][A-Za-z0-9._/-]*$", branch ) or ".." in branch or branch.endswith( ( "/", ".lock" ) ):
		fail( f"{where}: '{branch}' is not a valid branch name" )

	return branch


def convert_content( c, out, allow, local_file ):

	r = {}
	r["hosting_user"] = name   ( get( c, "hosting_user", "gitcontent"      , str, "content" ), "content.hosting_user" )
	r["hosting_home"] = abspath( get( c, "hosting_home", "/home/gitcontent", str, "content" ), "content.hosting_home" )
	r["file_owner"  ] = name   ( get( c, "file_owner"  , "content"         , str, "content" ), "content.file_owner"   )

	# The instance's default deploy branch (Q66): the default of each repo's branch, git's
	# init.defaultBranch for the hosting user, and the binary's default.
	#
	r["branch"] = branch_name( get( c, "branch", "deploy", str, "content" ), "content.branch" )

	# The identity of server commits (B2). The email defaults to <file owner>@<host name>,
	# which needs the host name: left empty here, the server fills it in.
	#
	identity = get( c, "identity", {}, dict, "content" )
	r["identity_name" ] = get( identity, "name" , r["file_owner"], str, "content.identity" )
	r["identity_email"] = get( identity, "email", ""             , str, "content.identity" )


	# Admins: developers with full rights in gitolite-admin and the developer rights of
	# spec §3.4 on the managed repos. Their public key goes into gitolite's keydir.
	#
	admins = get( c, "admins", [], list, "content" )

	if not admins:
		fail( "content.admins: at least one admin is required, or nobody can configure gitolite" )

	r["admin_name"] = []
	r["admin_key" ] = []

	for i, a in enumerate( admins ):

		where = f"content.admins[{i}]"

		if not isinstance( a, dict ):
			fail( f"{where}: expected a mapping with name and key" )

		n = get( a, "name", None, str, where ) or fail( f"{where}.name is required" )

		# gitolite user names: letters, digits, and . _ - @, starting with a letter or digit.
		#
		if not re.match( r"^[A-Za-z0-9][A-Za-z0-9._@-]*$", n ):
			fail( f"{where}.name: '{n}' is not a valid gitolite user name" )

		if n == r["file_owner"] or n in r["admin_name"]:
			fail( f"{where}.name: '{n}' is used twice (the file owner's gitolite name is reserved)" )

		r["admin_name"].append( n )
		r["admin_key" ].append( local_file( get( a, "key", None, str, where ) or fail( f"{where}.key is required" ), f"{where}.key" ) )


	# Repos. `deploy: false` marks a repo that is only used as a submodule: it gets the
	# access rules, but no tree.
	#
	repos = get( c, "repos", [], list, "content" )

	fields = [ "name", "deploy", "tree", "git_dir", "branch", "runtime_group", "remove_dot_git" ]

	for f in fields:
		r[f"repo_{f}"] = []

	for i, repo in enumerate( repos ):

		where = f"content.repos[{i}]"

		if not isinstance( repo, dict ):
			fail( f"{where}: expected a mapping" )

		n = get( repo, "name", None, str, where ) or fail( f"{where}.name is required" )

		if not REPO_RE.match( n ) or n == "gitolite-admin":
			fail( f"{where}.name: '{n}' is not a valid repo name" )

		if n in r["repo_name"]:
			fail( f"{where}.name: '{n}' is used twice" )

		deploy = get( repo, "deploy", True, bool, where )
		branch = branch_name( get( repo, "branch", r["branch"], str, where ), f"{where}.branch" )

		tree = git_dir = group = ""
		remove = "false"

		if deploy:

			tree    = abspath( get( repo, "tree"   , f"{out['path_trees']}/{n}"        , str, where ), f"{where}.tree"    )
			git_dir = abspath( get( repo, "git_dir", f"{out['path_git_dirs']}/{n}.git" , str, where ), f"{where}.git_dir" )
			group   = name( get( repo, "runtime_group", None, str, where ) or fail( f"{where}.runtime_group is required" ), f"{where}.runtime_group" )
			remove  = "true" if get( repo, "remove_dot_git", False, bool, where ) else "false"

			if group in DENIED_GROUPS:
				fail( f"{where}.runtime_group: '{group}' grants root-equivalent rights, it is never allowed" )

			if not any( fnmatch.fnmatchcase( group, pattern ) for pattern in allow ):
				fail( f"{where}.runtime_group: '{group}' is not in runtime_groups {allow}" )

		r["repo_name"          ].append( n                                  )
		r["repo_deploy"        ].append( "true" if deploy else "false"      )
		r["repo_tree"          ].append( tree                               )
		r["repo_git_dir"       ].append( git_dir                            )
		r["repo_branch"        ].append( branch                             )
		r["repo_runtime_group" ].append( group                              )
		r["repo_remove_dot_git"].append( remove                             )

	return r


def main():

	if len( sys.argv ) != 2:
		print( "usage: config.py <config.yml>", file=sys.stderr )
		return 2

	try:
		out = convert( sys.argv[1] )

	except ( ConfigError, yaml.YAMLError, OSError ) as e:
		print( f"configuration error: {e}", file=sys.stderr )
		return 1

	print( "# Generated by installer/lib/config.py from", sys.argv[1], "- do not edit." )

	for key, value in out.items():

		values = value if isinstance( value, list ) else [ value ]

		print( f"set --global gtf_{key}", *map( fish_quote, values ) )

	return 0


if __name__ == "__main__":
	sys.exit( main() )
