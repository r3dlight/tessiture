#!/bin/sh
# Builds the HTML manuals in docs/html/ from the Markdown files.
# Each page is standalone: the stylesheet and the images are embedded.
# Requires pandoc (sudo apt install pandoc).
set -e
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1)
mkdir -p html
build() { # file language title footer
    printf '<footer>%s</footer>\n' "$4" > html/.footer
    pandoc "$1.md" -f gfm -t html5 --standalone --embed-resources \
        --css manual.css --lua-filter links.lua --include-after-body html/.footer \
        --metadata pagetitle="$3" --metadata lang="$2" -o "html/$1.html"
    rm html/.footer
    echo "docs/html/$1.html"
}
build MANUAL en "Tessiture — user manual" "Tessiture $version · r3dlight · GPL-3.0"
build MANUEL.fr fr "Tessiture — manuel d'utilisation" "Tessiture $version · r3dlight · GPL-3.0"
