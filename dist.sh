#!/bin/sh
# Assemble the site for publishing in dist/. Nothing from media/ is copied.
# Set BUNDLE=1 to include the freely released software in bundle/.
# Usage: ./dist.sh [source-url]
# For a private server, set MEDIA=1 to load media/ next to index.html and
# HOME_URL to return to another page instead of the built-in game list.
set -e
cd "$(dirname "$0")"
source_url=${1:-}
home_url=${HOME_URL:-}
net_ws=${NET_WS_URL:-}
media=
bundled=false
[ "${MEDIA:-}" = 1 ] && media=media/
if [ "${BUNDLE:-}" = 1 ]; then
  media=bundle/
  bundled=true
  sum="sha256sum"
  command -v sha256sum >/dev/null || sum="shasum -a 256"
  (cd bundle && $sum -c SHA256SUMS >/dev/null) || { echo "bundle/ does not match bundle/SHA256SUMS" >&2; exit 1; }
fi
for url in "$source_url" "$home_url" "$net_ws"; do
  case $url in *[!A-Za-z0-9:/._~-]*) echo "invalid URL: $url" >&2; exit 1 ;; esac
done

./build.sh

# Every build gets its own folder, so browsers never mix old and new files.
version=$({ echo "$source_url $home_url $net_ws $media $bundled"; cat web/*.js web/*.css web/*.svg web/x68k.wasm; } | cksum | cut -d' ' -f1)-$(wc -c < web/x68k.wasm | tr -d ' ')
rm -rf dist
mkdir -p "dist/$version" dist/about
cp web/*.js web/*.css web/*.svg web/x68k.wasm "dist/$version/"
sed -e "s#\"style.css\"#\"$version/style.css\"#" -e "s#\"main.js\"#\"$version/main.js\"#" \
    -e "s#\"favicon.svg\"#\"$version/favicon.svg\"#" web/index.html > dist/index.html
cat > "dist/$version/config.js" <<CONF
export const config = { media: '$media', bundled: $bundled, home: '$home_url', source: '$source_url', docs: 'about/', netWs: '$net_ws' };
CONF

cp LICENSE dist/about/LICENSE.txt
cp NOTICE.md dist/about/NOTICE.txt
cp -R licenses dist/about/licenses
if [ $bundled = true ]; then
  # Copy only the checked files.
  for f in catalog.json fonts/fonts.json README.md SHA256SUMS $(cut -c67- bundle/SHA256SUMS); do
    mkdir -p "dist/bundle/$(dirname "$f")"
    cp "bundle/$f" "dist/bundle/$f"
  done
fi
touch dist/.nojekyll
echo "dist/ is ready ($version)"
