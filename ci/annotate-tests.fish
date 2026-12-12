#!/usr/bin/env fish
#
# Turn the failures in the output of `cargo test` into GitHub Actions error annotations: one per failed
# test, with its output (cut at 3000 characters). The job log needs a login, annotations don't. Used by
# .github/workflows/ci.yml.
#
#   ci/annotate-tests.fish <cargo test output>

function annotate --argument-names name
	set --local text ( string join \n -- $argv[2..] | string trim | string sub --length 3000 | string collect )
	set text ( string replace --all '%' '%25' -- $text | string replace --all \r '%0D' | string join '%0A' )
	echo "::error title=test $name failed::$text"
end

set --local name
set --local lines
set --local found 0

for line in ( cat $argv[1] )

	if set --local match ( string match --regex --groups-only -- '^---- (\S+) stdout ----$' $line )

		set --query name[1]; and annotate $name $lines
		set name  $match
		set lines
		set found ( math $found + 1 )

	else if test "$line" = "failures:"

		set --query name[1]; and annotate $name $lines
		set --erase name

	else if set --query name[1]

		set --append lines $line

	end

end

test $found -gt 0; or echo "::error title=cargo test failed::no test output found: see the job log"
