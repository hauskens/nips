#!/usr/bin/env bash
# Regenerate each provider's snapshot and open or update one pull request per
# provider whose data changed and passed the flake checks (all but `vm`).
# One provider failing never stops the others; the script exits 1 at the end
# if any did. Run by .github/workflows/update-data.yml.
#
# Needs: NIPS (path to the nips binary), BASE (branch the PRs target),
# GH_TOKEN (for gh), and a checkout of BASE with push access.
set -uo pipefail

: "${NIPS:?}" "${BASE:?}"

system=$(nix eval --raw --impure --expr builtins.currentSystem)
base_sha=$(git rev-parse HEAD)
body=$(mktemp)
log=$(mktemp)
failed=()

# Every check but `vm`, which needs KVM. New checks are picked up automatically.
checks() {
	nix flake check --no-build -L || return
	nix eval --json ".#checks.$system" \
		--apply 'c: builtins.filter (n: n != "vm") (builtins.attrNames c)' |
		jq -r --arg s "$system" '".#checks.\($s).\(.[])"' |
		xargs nix build -L --no-link
}

update() {
	local p=$1 branch="update/$1" file="data/$1.json"

	"$NIPS" generate "$p" | tee "$log" || return
	if git diff --quiet -- "$file"; then
		return 0
	fi

	# An open PR that already holds this data (apart from `updated`) is left alone.
	if [ "$(gh pr view "$branch" --json state -q .state 2>/dev/null)" = OPEN ] &&
		git fetch --quiet origin "$branch" &&
		cmp -s <(git show FETCH_HEAD:"$file" | jq -S 'del(.updated)') \
			<(jq -S 'del(.updated)' "$file"); then
		echo "$p: open PR $branch is already up to date"
		return 0
	fi

	# Nix only sees tracked files: stage the snapshot before checking it.
	git add -- "$file"
	checks || return

	{
		echo "Automated update of \`$file\` from upstream."
		echo
		# shellcheck disable=SC2016 # literal backticks: Markdown code
		echo 'Flake checks passed on this snapshot (except `vm`, which needs KVM).'
		echo
		echo '```'
		head -c 60000 "$log"
		echo '```'
	} >"$body"

	git switch --quiet -C "$branch" &&
		git commit --quiet -m "data: update $p" &&
		git push --quiet --force origin "$branch" || return

	# One branch per provider: an open PR is updated in place.
	if [ "$(gh pr view "$branch" --json state -q .state 2>/dev/null)" = OPEN ]; then
		gh pr edit "$branch" --body-file "$body"
	else
		gh pr create --base "$BASE" --head "$branch" \
			--title "data: update $p" --body-file "$body"
	fi
}

# Every provider has a data/<kind>.json snapshot named after its CLI value.
for f in data/*.json; do
	p=$(basename "$f" .json)
	echo "::group::$p"
	if ! update "$p"; then
		echo "::error::$p: update failed"
		failed+=("$p")
	fi
	# Start the next provider from a clean BASE.
	git reset --quiet --hard "$base_sha"
	git switch --quiet --detach "$base_sha"
	echo "::endgroup::"
done

if [ ${#failed[@]} -gt 0 ]; then
	echo "::error::failed: ${failed[*]}"
	exit 1
fi
