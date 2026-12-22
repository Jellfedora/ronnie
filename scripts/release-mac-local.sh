#!/usr/bin/env bash
# Finishes a release from this Mac when GitHub had no macOS machine for it (its macOS jobs cancelled,
# « not acquired by Runner »): ./scripts/release-mac-local.sh build|publish <run id of the Release workflow>
# To run on the tag's commit, once `cargo test --locked` has passed here: it stands for GitHub's macOS tests.
#   build    the macOS archives, signed, in dist/
#   publish  them and GitHub's Linux and Windows ones, on floor and as a GitHub release
#            (the same steps as release.yml's publish job)
# The certificate, the update key and floor's token are read from ~/.ronnie-signing.
set -euo pipefail
cd "$(dirname "$0")/.."
step=${1:?usage: scripts/release-mac-local.sh build|publish <run id>}
run=${2:?the Release workflow run id}
keys=$HOME/.ronnie-signing
floor=https://185.245.143.130/floor
mac=(ronnie-aarch64-apple-darwin.tar.gz ronnie-universal-apple-darwin.tar.gz)

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tag="v$version"
[[ $(git rev-parse HEAD) == $(git rev-parse "$tag^{commit}") ]] || { echo "HEAD n'est pas $tag" >&2; exit 1; }
[[ -z $(git status --porcelain --untracked-files=no) ]] || { echo "des fichiers suivis sont modifiés" >&2; exit 1; }
[[ $(gh run view "$run" --json headSha,workflowName --jq '.workflowName+" "+.headSha') == "Release $(git rev-parse HEAD)" ]] || { echo "ce run n'est pas la release de $tag" >&2; exit 1; }

work=$(mktemp -d)
keychain=$work/sign.keychain-db
before=()
clean() {
    if [[ ${#before[@]} -gt 0 ]]; then security list-keychains -d user -s "${before[@]}"; fi
    if [[ -f $keychain ]]; then security delete-keychain "$keychain"; fi
    rm -rf "${work:?}"
}
trap clean EXIT

case $step in
build)
    # The certificate in a keychain of its own, among those searched only while signing.
    while IFS= read -r k; do before+=("$k"); done < <(security list-keychains -d user | sed 's/^ *"//; s/"$//')
    pass=$(openssl rand -hex 16)
    security create-keychain -p "$pass" "$keychain"
    # Never locked by itself: after 5 minutes by default, less than the build takes.
    security set-keychain-settings "$keychain"
    security unlock-keychain -p "$pass" "$keychain"
    security import "$keys/ronnie-signing.p12" -k "$keychain" -P "$(cat "$keys/p12-password.txt")" -T /usr/bin/codesign >/dev/null
    security set-key-partition-list -S apple-tool:,apple: -k "$pass" "$keychain" >/dev/null
    security list-keychains -d user -s "$keychain" "${before[@]}"
    RONNIE_SIGN_IDENTITY="Ronnie Code Signing" scripts/package.sh
    # The archive's app: whole, signed by the certificate, this version.
    tar -xzf "dist/${mac[0]}" -C "$work"
    codesign --verify --deep "$work/Ronnie.app"
    signed=$(codesign -dvv "$work/Ronnie.app" 2>&1)
    [[ $signed == *"Authority=Ronnie Code Signing"* ]] || { echo "signature inattendue" >&2; exit 1; }
    [[ $("$work/Ronnie.app/Contents/MacOS/ronnie" --version) == "ronnie $version" ]] || { echo "version inattendue" >&2; exit 1; }
    echo "Mac prêt : ronnie $version, signé."
    ;;
publish)
    # GitHub must be done with it (it would publish too), its two other systems built and tested.
    [[ $(gh run view "$run" --json status --jq .status) == completed ]] || { echo "la release tourne encore sur GitHub" >&2; exit 1; }
    ci=$(gh run list --workflow ci.yml --commit "$(git rev-parse HEAD)" --limit 1 --json databaseId --jq '.[0].databaseId')
    for r in "$run" "$ci"; do
        ok=$(gh run view "$r" --json jobs --jq '[.jobs[] | select((.name | test("ubuntu|windows")) and .conclusion == "success")] | length')
        [[ $ok == 2 ]] || { echo "Linux ou Windows n'est pas passé (run $r)" >&2; exit 1; }
    done
    if gh release view "$tag" >/dev/null 2>&1; then echo "$tag est déjà publiée" >&2; exit 1; fi
    for f in "${mac[@]}"; do cp "dist/$f" "$work/"; done
    mkdir "$work/dist"
    mv "$work"/*.tar.gz "$work/dist/"
    gh run download "$run" --dir "$work/github"
    find "$work/github" -type f -exec mv {} "$work/dist/" \;
    for f in ronnie-x86_64-pc-windows-msvc.zip Ronnie-x86_64.AppImage; do
        [[ -s $work/dist/$f ]] || { echo "il manque $f" >&2; exit 1; }
    done
    # The notes: this version's, then those of the versions never published since floor's latest.
    online=$(curl --fail -sS --retry 3 "$floor/v1/ronnie/release" | jq -er .version)
    awk -v v="$version" -v last="$online" '
        /^## \[/ {
            if (index($0, "[" last "]")) exit
            if (index($0, "[" v "]")) { found = 1; next }
            if (found) { split($0, name, /[][]/); print "## " name[2]; next }
        }
        found { print }
    ' CHANGELOG.md >"$work/notes.md"
    [[ -s $work/notes.md ]] || { echo "pas de notes pour $version dans CHANGELOG.md" >&2; exit 1; }
    # Signed, and checked with the public key Ronnie carries, before anything is sent. macOS's own openssl
    # doesn't know Ed25519: Homebrew's.
    openssl=$(brew --prefix openssl@3)/bin/openssl
    public=$("$openssl" pkey -in "$keys/update-ed25519.pem" -pubout -outform DER | tail -c 32 | base64)
    carried=$(sed -n 's/^const UPDATE_KEY: &str = "\(.*\)";/\1/p' src/update.rs)
    [[ $public == "$carried" ]] || { echo "la clé de signature n'est pas celle de src/update.rs" >&2; exit 1; }
    for f in "$work"/dist/*; do "$openssl" pkeyutl -sign -inkey "$keys/update-ed25519.pem" -rawin -in "$f" -out "$work/$(basename "$f").sig"; done
    # The token by a file: not on the command line.
    (umask 077 && printf 'Authorization: Bearer %s\n' "$(cat "$keys/floor-publish-token")" >"$work/auth")
    for f in "$work"/dist/*; do
        name=$(basename "$f")
        curl --fail-with-body -sS --retry 3 -T "$f" -H "@$work/auth" -H "X-Signature: $(base64 <"$work/$name.sig" | tr -d '\n')" \
            -H "Content-Type: application/octet-stream" "$floor/v1/ronnie/releases/$version/files/$name"
        echo
    done
    # Every archive is there: the version becomes the latest, with its notes.
    jq -n --rawfile notes "$work/notes.md" '{notes: $notes}' | curl --fail-with-body -sS --retry 3 -X PUT -H "@$work/auth" -H "Content-Type: application/json" --data-binary @- "$floor/v1/ronnie/releases/$version"
    echo
    gh release create "$tag" "$work"/dist/* --title "Ronnie $version" --notes-file "$work/notes.md"
    ;;
*)
    echo "étape inconnue : $step (build ou publish)" >&2
    exit 1
    ;;
esac
