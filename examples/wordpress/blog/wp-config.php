<?php
/**
 * WordPress's configuration, without secrets: the database password and the keys are in
 * /etc/wordpress/blog.php on the server (in the etc repo), readable by the site's group only.
 */
require '/etc/wordpress/blog.php';

$table_prefix = 'wp_';

// The code comes from git: WordPress doesn't install or update plugins, themes or itself on the server.
// Update them in the repo, and push.
define( 'DISALLOW_FILE_MODS', true );

define( 'WP_DEBUG', false );

if ( ! defined( 'ABSPATH' ) ) {
	define( 'ABSPATH', __DIR__ . '/' );
}

require_once ABSPATH . 'wp-settings.php';
