<?php
/**
 * WordPress's configuration, without secrets: the database password and the keys are in
 * /etc/wordpress/<repo>.php on the server (in the etc repo), readable by the site's group only. The
 * site's PHP pool names it, in WORDPRESS_SECRETS. It also gives this server's address, WP_HOME, so the
 * same repo runs on any server.
 */
$secrets = getenv( 'WORDPRESS_SECRETS' ) or die( 'WORDPRESS_SECRETS is not set: see the PHP pool' );

require $secrets;

$table_prefix = 'wp_';

// WordPress's own files are at the site's root.
define( 'WP_SITEURL', WP_HOME );

// The code comes from git: WordPress doesn't install or update plugins, themes or itself on the server.
// Update them in the repo, and push.
define( 'DISALLOW_FILE_MODS', true );

define( 'WP_DEBUG', false );

if ( ! defined( 'ABSPATH' ) ) {
	define( 'ABSPATH', __DIR__ . '/' );
}

require_once ABSPATH . 'wp-settings.php';
