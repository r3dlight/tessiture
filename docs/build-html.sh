#!/bin/sh
# Produit les manuels en HTML dans docs/html/, à partir des fichiers Markdown.
# Chaque page est autonome : la feuille de style et les images y sont incluses.
# Nécessite pandoc (sudo apt install pandoc).
set -e
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1)
mkdir -p html
build() { # fichier langue titre pied
    printf '<footer>%s</footer>\n' "$4" > html/.footer
    pandoc "$1.md" -f gfm -t html5 --standalone --embed-resources \
        --css manual.css --lua-filter links.lua --include-after-body html/.footer \
        --metadata pagetitle="$3" --metadata lang="$2" -o "html/$1.html"
    rm html/.footer
    echo "docs/html/$1.html"
}
build MANUAL en "Tessiture — user manual" "Tessiture $version · r3dlight · GPL-3.0"
build MANUEL.fr fr "Tessiture — manuel d'utilisation" "Tessiture $version · r3dlight · GPL-3.0"
