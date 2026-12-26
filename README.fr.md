<img src="docs/logo.svg" alt="Tessiture" width="230">

# Tessiture

*[English](README.md) · Français*

Éditeur de hauteur **monophonique** pour Linux, sous forme de plugin CLAP et VST3. Il capture une
voix ou un instrument solo pendant la lecture de l'hôte, détecte les notes et les affiche dans un
piano-roll, colorées selon leur justesse.

Le projet existe parce qu'aucun éditeur de hauteur note par note ne tourne nativement sous Linux
dans un séquenceur comme Bitwig Studio.

![L'interface de Tessiture avec une prise analysée](docs/tessiture.fr.png)

## État du projet

Tessiture est utilisable mais encore en développement. Il analyse une prise et permet de corriger la
hauteur, la dérive, le vibrato et le placement dans le temps de ses notes, avec calage sur une gamme
et aimantation sur la grille de tempo. Les notes corrigées sont rejouées en synchro avec l'hôte, et
le reste de l'audio traverse le plugin sans être modifié.

Ce qui a été vérifié à ce stade :

- Par les tests automatiques, sur des signaux de synthèse : détection, transposition, dérive et
  vibrato, découpe et fusion, décalage dans le temps, grille de tempo, sauvegarde et rechargement de
  l'état.
- À la main dans Bitwig Studio sous Linux (CLAP), sur une vraie voix : capture, déplacement des
  notes, calage sur une gamme, dérive et vibrato, « Tout corriger », découpe et fusion, décalage
  dans le temps, aimantation sur la grille de tempo, réouverture d'un projet sauvegardé.
- Le bounce d'une piste corrigée dans Bitwig Studio a été confirmé lui aussi, et Bitwig propose bien
  de sauvegarder le projet après une correction.
- « Tout caler » a été confirmé lui aussi sur une vraie voix, après la correction de consonnes qui
  bourdonnaient quand elles étaient étirées.

### Ce que Tessiture ne fera pas

- **La polyphonie.** Séparer les notes d'un accord est un tout autre problème. Tessiture vise une
  source à une seule note à la fois.
- **L'intégration ARA.** Le plugin fonctionne par capture. Il enregistre ce qui passe pendant la
  lecture, ce qui marche dans n'importe quel hôte CLAP ou VST3.

## Fonctionnalités

- Capture de l'entrée, mono ou stéréo, telle que l'hôte la fournit (32 bits flottants), calée sur le
  transport de l'hôte.
- Une note corrigée d'une piste stéréo garde sa place entre les enceintes : chaque canal est corrigé
  pour lui-même, aux mêmes instants.
- Détection de hauteur de 65 Hz à 1100 Hz environ, par trames de 5 ms.
- Découpage en notes sur les changements de hauteur, les silences et les réattaques à la même
  hauteur. Un vibrato reste dans une seule note.
- Piano-roll où chaque note est dessinée à sa hauteur exacte, avec une épaisseur qui suit le niveau
  et la courbe de hauteur par-dessus.
- Couleur selon l'écart au demi-ton le plus proche : vert (juste, moins de 8 cents environ), ambre
  (approximatif, autour de 25 cents), rouge (faux, 40 cents et plus).
- Infobulle sur chaque note avec son nom, son écart en cents et sa durée.
- Déplacement des notes à la souris, par demi-tons ou librement, jusqu'à une octave. Un clic corrige
  toutes les notes. Chaque modification des notes peut être annulée et rétablie, l'effacement de la
  prise compris (les cent dernières sont gardées) ; une nouvelle capture repart d'un historique vide.
- Transposition de toute la prise, d'une octave ou d'un demi-ton vers le haut ou vers le bas, en
  gardant les corrections de chaque note.
- Calage sur une gamme : chromatique, majeure, mineure, mineure harmonique, pentatoniques, dans
  n'importe quelle tonalité.
- Réglage de la dérive et du vibrato, note par note ou pour toute la prise.
- Réglage du timbre et du souffle des notes descendues de plus de trois demi-tons.
- Écoute de la prise depuis le plugin, hôte à l'arrêt, avec un curseur de lecture qu'on déplace
  dans la règle pour revenir en arrière ou aller en avant.
- Découpe et fusion de notes, pour rattraper une détection qui s'est trompée.
- Décalage d'une note dans le temps, quand elle a été chantée en avance ou en retard.
- Transposition qui conserve la durée et les formants (le timbre ne « monte » pas avec la note).
- Lecture des notes corrigées en synchro avec le transport, et bouton pour réécouter l'original.
- La prise et les corrections sont sauvegardées avec le projet de l'hôte.
- Vue d'ensemble cliquable de toute la prise, tête de lecture, fenêtre redimensionnable.
- Interface en français et en anglais.

## Compatibilité

Tessiture est un plugin CLAP et VST3, donc en principe il tourne dans tout hôte qui charge l'un de
ces formats. **Seule la version CLAP dans Bitwig Studio sous Linux a réellement été essayée**. Tout
le reste, ci-dessous, se déduit des formats acceptés par chaque hôte et reste à vérifier. Les
retours sont bienvenus.

**Systèmes d'exploitation**

- **Linux x86-64** est le seul système testé. Il faut X11 ou XWayland.
- **Windows x86-64** est compilé par l'intégration continue, qui y lance aussi les tests et
  clap-validator. Personne n'a ouvert cette version dans un hôte ni vu sa fenêtre.
- **macOS** est pris en charge par la bibliothèque sur laquelle le plugin est construit (nih-plug),
  mais le plugin n'y a jamais été compilé ni lancé, et il faudrait le signer pour qu'il se charge
  sans avertissement.

**Hôtes qui devraient convenir**

| Hôte | Systèmes | Format |
|---|---|---|
| Bitwig Studio | Linux, Windows, macOS | CLAP (testé sous Linux) ou VST3 |
| Reaper | Linux, Windows, macOS | CLAP ou VST3 |
| Ardour, Mixbus | Linux, Windows, macOS | VST3 |
| Qtractor, Zrythm | Linux | CLAP ou VST3 |
| Renoise, Tracktion Waveform | Linux, Windows, macOS | VST3 |
| Studio One | Windows, macOS (Linux en bêta) | VST3, CLAP sur les versions récentes |
| Ableton Live, Cubase, Nuendo | Windows, macOS | VST3 |
| FL Studio | Windows, macOS | VST3 ou CLAP |

**Hôtes qui ne peuvent pas le charger**

- **Logic Pro et GarageBand** n'acceptent que les Audio Units, que Tessiture ne fournit pas.
- **Pro Tools** n'accepte que l'AAX, que Tessiture ne fournit pas non plus.

**Ce que le plugin demande à l'hôte**

- **La position de lecture.** La capture et la relecture corrigée sont calées dessus. Tous les DAW
  courants la donnent, mais c'est le premier point à vérifier dans un nouvel hôte.
- **Le tempo**, facultatif. Sans lui, la règle reste en secondes et les notes ne s'aimantent pas sur
  la grille.
- Rien d'autre. Tessiture fonctionne par capture et n'a donc besoin d'aucune intégration
  particulière comme ARA.

## Installation

### Depuis une publication

Chaque version de la [page des publications](https://github.com/r3dlight/tessiture/releases/latest)
propose une archive pour Linux x86-64, compilée sous Ubuntu 22.04, avec les deux plugins, un script
d'installation et les manuels. Téléchargez-la, puis :

```sh
tar xzf Tessiture-*-linux-x86_64.tar.gz
cd Tessiture-*-linux-x86_64
./install.sh
```

Le script copie le plugin CLAP dans `~/.clap`. Pour un hôte qui ne gère que le VST3, lancez plutôt
`./install.sh vst3`, qui copie le plugin VST3 dans `~/.vst3`. `./install.sh uninstall` retire les
deux. Relancez ensuite le scan des plugins dans l'hôte. Le plugin a besoin de X11 ou XWayland, et
d'OpenGL.

La suite de cette section concerne la compilation depuis les sources.

### Prérequis

- Linux x86-64 avec X11 ou XWayland, et OpenGL.
- [Rust](https://rustup.rs) et Cargo. La version stable suffit (vérifié avec Rust 1.100).
- Les paquets de développement suivants (noms Debian, Ubuntu, Pop!_OS) :

```sh
sudo apt install build-essential pkg-config \
    libx11-dev libx11-xcb-dev libxcursor-dev libxcb1-dev libxcb-icccm4-dev libxcb-dri2-0-dev \
    libxkbcommon-dev libgl-dev libasound2-dev libjack-jackd2-dev
```

`libasound2-dev` et `libjack-jackd2-dev` ne servent qu'au binaire autonome.

### Compilation

```sh
cargo xtask bundle tessiture --release
```

Les plugins sont créés dans `target/bundled/` : `Tessiture.clap` et `Tessiture.vst3`.

### Mise en place

```sh
mkdir -p ~/.clap && cp target/bundled/Tessiture.clap ~/.clap/
# ou, pour un hôte qui ne gère que le VST3 :
mkdir -p ~/.vst3 && cp -r target/bundled/Tessiture.vst3 ~/.vst3/
```

N'installez qu'un des deux formats pour éviter les doublons dans la liste de l'hôte, puis relancez
le scan des plugins.

## Utilisation

Un [manuel d'utilisation](docs/MANUEL.fr.md) complet reprend tout ce qui suit plus en détail.
`docs/build-html.sh` en tire des pages HTML autonomes dans `docs/html/` (il faut pandoc, et
l'apparence se règle dans `docs/manual.css`).

1. Posez Tessiture sur la piste à analyser et ouvrez sa fenêtre.
2. Cliquez sur **Capturer**. Le bouton passe au rouge et la prise est armée.
3. Lancez la lecture sur le passage voulu. La forme d'onde défile pendant la capture.
4. Arrêtez la lecture ou cliquez sur **Arrêter**. L'analyse démarre et les notes apparaissent.

**Effacer** oublie la prise ; **Annuler** la ramène avec ses corrections, tant qu'aucune autre prise
n'a été capturée depuis. Une nouvelle capture remplace la précédente pour de bon, sauf si elle dure
moins d'un dixième de seconde : une capture lancée par erreur laisse la prise en place.

### Corriger

| Geste | Effet |
|---|---|
| Clic sur une note | La sélectionner et l'entendre seule, transport à l'arrêt (un clic dans le vide désélectionne et la fait taire) |
| Glisser une note vers le haut ou le bas | La transposer, en la posant sur une note juste de la gamme. La note est rejouée à chaque nouvelle hauteur |
| Alt + glisser | Réglage fin, sans aimantation |
| Glisser une note vers la gauche ou la droite | L'avancer ou la retarder, jusqu'à une demi-seconde, avec aimantation de son début sur la grille de tempo |
| Alt + glisser vers la gauche ou la droite | La placer librement, sans aimantation sur la grille |
| Double-clic sur une note | La caler sur la note de la gamme la plus proche |
| Clic droit sur une note | Ouvrir son menu (couper, fusionner, caler, remettre comme à l'origine) |
| **Tout corriger** | Caler toutes les notes sur la note de la gamme la plus proche, dans la mesure fixée par le pourcentage voisin |
| **Tout caler** | Poser le début de chaque note sur la ligne la plus proche de la grille de tempo, dans la mesure fixée par le pourcentage voisin |
| **Annuler** | Revenir sur la dernière modification, **Effacer** compris |
| **Rétablir** | Refaire la modification qui vient d'être annulée |
| **Original** | Écouter la prise sans les corrections, pour comparer |
| **Transposer** | Monter ou descendre toute la prise d'une octave ou d'un demi-ton |
| **Écouter** / **Arrêter** | Jouer la prise depuis le curseur de lecture, hôte à l'arrêt, ou l'interrompre |
| Clic ou glisser dans la règle du temps | Placer le curseur de lecture ; pendant l'écoute, le son le suit |
| Double-clic dans la règle du temps | Écouter la prise depuis cet endroit |

**Gamme.** Les deux listes à gauche de la deuxième barre choisissent la tonique et la gamme. Les
notes de la gamme sont éclaircies dans la grille, et tout calage (glisser, double-clic, « Tout
corriger ») vise ces notes-là. En « Chromatique », toutes les notes sont permises. Les noms de notes
sont en notation anglo-saxonne (C = do).

**Dérive et vibrato.** Les deux curseurs dosent ce qui est conservé de la forme d'une note. À 100 %
elle reste telle qu'elle a été chantée, et à 0 % la dérive lente (une note qui monte ou descend peu
à peu) ou le vibrato disparaît. Ils agissent sur la note sélectionnée, ou sur toutes les notes quand
aucune n'est sélectionnée. La courbe blanche montre le résultat. Les deux à 0 % donnent une note
parfaitement droite qui sonne « robot », alors descendez par paliers.

**Timbre et souffle.** Deux autres curseurs, de 0 % à 200 %, règlent le son des notes descendues de
plus de trois demi-tons ; ils sont grisés tant qu'aucune note visée ne l'est. Le timbre dit à quel
point les résonances de la voix descendent avec la note (vers 0 %, une voix plus fine qui peut
sonner âgée et rauque ; vers 200 %, plus sombre et plus large). Le souffle dit combien de souffle
est laissé entre les impulsions de la voix (vers 0 %, plus net mais plus synthétique ; vers 200 %,
plus voilé). 100 % est le réglage par défaut.

**Écouter depuis le plugin.** Hôte à l'arrêt, **Écouter** joue la prise seule à partir du curseur
de lecture. Un clic ou un glisser dans la règle du temps déplace ce curseur, pendant l'écoute
aussi : c'est ainsi qu'on revient en arrière ou qu'on saute en avant. Pendant que l'hôte joue, le
curseur suit sa tête de lecture, qu'un plugin ne peut pas déplacer.

**Couper et fusionner.** Quand la détection a réuni deux notes en une, ou coupé une note en deux, le
menu du clic droit permet de la corriger. « Couper ici » coupe la note à l'endroit du clic. Chaque
moitié garde les réglages de la note et se déplace ensuite seule. « Fusionner avec la précédente /
la suivante » réunit deux notes séparées par moins de 150 ms. La note obtenue se place à la hauteur
qu'avait la plus longue des deux. Ni l'une ni l'autre ne change le son tant que vous ne déplacez
rien, et les deux s'annulent comme le reste.

**Placement dans le temps.** Glisser une note de côté l'avance ou la retarde. Un geste est soit une
transposition, soit un décalage, selon son premier mouvement, et une note ne glisse donc jamais dans
le temps pendant que vous l'accordez. Une note entourée de silence se déplace entière et garde sa
durée. C'est le silence autour qui s'étire ou se resserre. Les notes qui se touchent partagent leurs
frontières. Une note prise dans une phrase se déplace donc entière elle aussi, en allongeant une
voisine et en raccourcissant l'autre, sans qu'aucune puisse être comprimée à moins de 40 % de sa
durée. Les consonnes et les souffles ne sont pas étirés. Ils voyagent avec les notes, et ce sont les
voyelles et les silences qui cèdent. Le contour laissé derrière montre où la note a été chantée,
l'infobulle indique de combien de millisecondes elle a bougé, et « Remettre comme à l'origine »,
dans le menu du clic droit, la replace.

**Grille de tempo.** Dès que l'hôte a donné son tempo (dès que le plugin a traité de l'audio), la
règle compte les mesures au lieu des secondes et les lignes verticales suivent les mesures, les
temps et leurs divisions, jusqu'à la double croche quand on zoome. Pendant qu'on glisse une note de
côté, son début se pose sur la ligne la plus proche, ou revient là où il a été chanté si c'est plus
près, et la ligne sur laquelle il est posé s'allume. Zoomez pour une grille plus fine, ou tenez Alt
pour placer la note librement. **Tout caler** fait de même pour toutes les notes d'un coup, sur la
grille affichée. Avec le pourcentage voisin du bouton à 50 %, chaque note ne fait que la moitié du
chemin, ce qui resserre le rythme en gardant du naturel. Dans une phrase chantée d'un seul souffle,
aucune note ne gagne ni ne perd plus d'un cinquième de sa durée, si bien qu'une courte note de
passage suit ses voisines au lieu d'être écrasée ou étirée. La grille suppose un tempo et une mesure
constants sur la durée de la prise.

Une note déplacée laisse son contour à sa place d'origine. Pour entendre le résultat, relancez la
lecture sur le même passage. Tessiture remplace l'entrée par la version corrigée à l'endroit des
notes déplacées. La piste doit donc rester à la même position qu'au moment de la capture. Si vous
déplacez le clip, refaites la prise.

### Obtenir une piste corrigée (bounce)

Tessiture corrige à la lecture. Pour figer le résultat dans un fichier audio, faites un bounce de la
piste dans l'hôte, en prenant le signal **après** les périphériques. Dans Bitwig Studio, c'est un
bounce « Pre-Fader » ou « Post-Fader » (pas « Pre-FX »), ou « Bounce in Place ». Le bounce doit
couvrir le passage capturé, à la même position. Vérifiez que le bouton **Original** est éteint et
que la capture n'est pas armée.

### Sauvegarde

La prise et les corrections sont enregistrées dans l'état du plugin, donc dans le projet de l'hôte à
chaque sauvegarde, et retrouvées à la réouverture, découpage des notes compris. La prise y est
stockée telle que l'hôte l'a fournie, en 32 bits flottants, mono ou stéréo. Cela représente environ
12 Mo par minute et par canal à 48 kHz avant compression. Une piste stéréo qui porte le même signal
sur ses deux canaux est stockée en mono. Si le projet est rouvert à une autre fréquence
d'échantillonnage, la prise est abandonnée, car ses positions ne correspondraient plus au transport.

L'état contient aussi ce que l'analyse a lu dans la prise : la courbe de hauteur, le niveau et la
hauteur de chaque note. Un projet rouvert retrouve donc ses notes et ses corrections exactement
comme elles ont été enregistrées, même avec une version ultérieure du plugin qui détecterait la
hauteur autrement. L'état porte un numéro de version (`VERSION` dans `src/persist.rs`) ; les projets
enregistrés avant qu'il existe sont analysés de nouveau à l'ouverture, comme ils l'ont toujours été.
Il en va de même d'un projet enregistré par une version du plugin plus récente que celle qui
l'ouvre : la prise, les bornes de ses notes et leurs corrections sont gardées, et l'enregistrement
écrit le format de la version en cours.

### Navigation

| Geste | Effet |
|---|---|
| Molette | Défiler en hauteur |
| Maj + molette | Défiler dans le temps |
| Ctrl + molette | Zoomer dans le temps, autour du pointeur |
| Ctrl + Maj + molette | Zoomer en hauteur |
| Glisser | Déplacer la vue |
| Double-clic, ou « Tout voir » | Recadrer sur toute la prise |
| Clic ou glisser dans la vue d'ensemble | Aller à cet endroit |

### Clavier

| Touche | Effet |
|---|---|
| Gauche, Droite | Sélectionner la note précédente ou suivante, et l'entendre |
| Haut, Bas | Déplacer la note sélectionnée sur la note suivante de la gamme |
| Alt + Haut, Alt + Bas | La déplacer d'un simple demi-ton, hors de la gamme s'il le faut |
| Suppr ou Retour arrière | Remettre la note sélectionnée comme elle a été chantée |
| Espace | Écouter la prise depuis le curseur, ou arrêter |
| Ctrl + Z | Annuler |
| Ctrl + Maj + Z, ou Ctrl + Y | Rétablir |

Le clavier n'atteint le plugin que lorsque sa fenêtre a le focus : cliquez d'abord dedans. Chaque
appui sur une flèche est une étape pour **Annuler**. Pendant que l'hôte joue, Espace ne fait rien
dans le plugin, et selon l'hôte une touche frappée dans la fenêtre du plugin peut ne pas lui
parvenir non plus.

Les noms de notes suivent la convention de Bitwig, où le do central (note MIDI 60) est **C3**.

### Langue

L'interface suit la langue du système (variables `LC_ALL`, `LC_MESSAGES`, `LANG`). Elle est en
français si cette langue commence par `fr`, en anglais sinon. Le bouton **FR / EN** en haut à droite
permet d'en changer, et le choix est enregistré avec l'état du plugin, donc avec le projet de
l'hôte.

## Limites actuelles

- Pour prévenir l'hôte qu'une correction a modifié le projet, le plugin fait avancer un paramètre
  caché. Bitwig Studio propose alors de sauvegarder, mais d'autres hôtes peuvent ne pas le faire.
  Dans le doute, sauvegardez le projet vous-même.
- La hauteur d'une prise stéréo est lue sur le mélange de ses deux canaux, et les deux canaux
  reçoivent la même correction. Cela convient à une voix enregistrée ou traitée en stéréo, pas à
  deux sources différentes à gauche et à droite.
- Le tampon de capture contient cinq minutes et occupe environ 58 Mo de mémoire par canal à 48 kHz.
- La transposition a été mesurée sur des signaux de synthèse et sur deux prises d'une voix d'homme,
  pas jugée à l'oreille sur beaucoup de voix. Sur ces prises, une octave plus bas, 81 à 90 % des
  trames des notes sortent à la hauteur voulue, et les autres surtout aux débuts et aux fins de
  notes, où aucune hauteur n'est lue. Le son garde un creux plus profond entre les impulsions de la
  voix qu'une voix chantée à cette hauteur (environ 21 dB contre 13 dB) : une octave entière vers le
  grave s'entend donc encore comme un traitement. Le timbre et le souffle d'un tel passage se
  règlent à l'oreille ; leurs valeurs par défaut ont été choisies sur une seule voix. Un tel passage
  demande environ un dixième de sa durée en calcul sur la machine où il a été écrit (8,5 s pour une
  prise de 99 s descendue d'une octave, analyse comprise). Vers une octave au-dessus, quelques pour cent
  des trames gardent une trace de l'octave d'origine.
- Un plugin ne peut pas déplacer la tête de lecture de l'hôte. Le curseur de lecture ne se déplace
  donc à la souris que lorsque l'hôte est à l'arrêt, pour l'écoute depuis le plugin, qui ne joue
  que la prise, sans les autres pistes.
- La grille de tempo suppose un tempo et une mesure constants. Avec une automation de tempo, les
  lignes s'écartent de celles de l'hôte.
- Le niveau affiché dans la vue d'ensemble est celui de la prise, pas celui des notes décalées.
- Une seule prise à la fois, de 5 minutes au maximum.
- Chaque instance réserve la mémoire de la prise dès son chargement : environ 58 Mo par canal à
  48 kHz, soit environ 115 Mo sur une piste stéréo.
- Une prise effacée reste en mémoire pour qu'**Annuler** puisse la ramener : jusqu'à environ 58 Mo à
  48 kHz pour cinq minutes en mono, et trois fois plus en stéréo (ses deux canaux et leur mélange).
  Elle est libérée par la capture suivante, par le chargement d'un projet ou par le retrait du
  plugin. Chaque découpe ou fusion gardée dans l'historique tient aussi une copie des courbes de
  hauteur et de niveau de la prise, ce qui est peu.
- Toutes les instances d'un projet partagent un seul thread d'arrière-plan pour l'analyse et les
  corrections : une correction demandée dans une instance attend celle qui se calcule dans une autre.
- Les raccourcis clavier demandent que la fenêtre du plugin ait le focus, et ils n'ont été essayés
  que hors d'un hôte : que l'hôte garde Espace ou Ctrl + Z pour lui dépend de l'hôte.
- Une prise est un passage d'un seul tenant. Quand le transport saute pendant la capture (une
  boucle, un clic dans la timeline), la prise s'arrête là et est analysée telle quelle, et la barre
  du haut le dit ; refaites la capture sans la boucle pour en avoir davantage. Une capture coupée
  ainsi avant d'avoir duré un dixième de seconde est ignorée comme toute capture aussi courte, et la
  barre du haut le dit aussi. Un déplacement du transport compte comme un saut à partir de deux
  blocs ou de 20 ms (`JUMP_SECONDS` dans `src/capture.rs`), pour qu'un hôte dont la position est un
  peu décalée n'arrête pas la prise. Cela n'a pas encore été essayé dans un hôte.
- Un hôte qui joue sans dire au plugin où il en est dans le morceau retrouve son entrée intacte :
  sans position, rien ne peut être capturé ni rejoué à sa place.
- Seul Linux a été essayé dans un hôte. La version Windows n'est faite et vérifiée que par
  l'intégration continue ; macOS n'est pas compilé.

## Développement

### Organisation du code

| Fichier | Rôle |
|---|---|
| `src/analysis.rs` | Détection de hauteur et découpage en notes. Indépendant du plugin, testé seul. |
| `src/capture.rs` | Tampon de capture sans verrou et état partagé entre les threads. |
| `src/editor.rs` | Interface (egui). |
| `src/i18n.rs` | Textes de l'interface, par langue. |
| `src/grid.rs` | Grille de tempo de l'hôte : mesures, temps, divisions, ligne la plus proche. |
| `src/shift.rs` | Transposition et décalage dans le temps des notes (TD-PSOLA), dérive et vibrato, mélange avec la prise. |
| `src/tract.rs` | Prédiction linéaire : résonances de la voix séparées de son excitation, pour les grands intervalles vers le grave. |
| `src/scale.rs` | Gammes et calage d'une hauteur sur une gamme. |
| `src/persist.rs` | Sauvegarde de la prise et des corrections dans l'état du plugin. |
| `src/lib.rs` | Le plugin : capture dans le thread audio, lancement de l'analyse en tâche de fond. |
| `src/main.rs` | Binaire autonome. |
| `xtask/` | Outil de création des bundles CLAP et VST3 de nih-plug. |
| `docs/` | Manuels d'utilisation (`MANUAL.md`, `MANUEL.fr.md`), leur conversion en HTML (`build-html.sh`, `manual.css`, `links.lua`, résultat dans `html/`), logo (`logo.svg`, `icon.svg` carré) et captures d'écran. |

Le code est mis en forme avec `cargo fmt` et ne produit aucun avertissement avec `cargo clippy
--all-targets`. Les commentaires du code, les messages des tests et les messages de commit sont en
anglais.

### Comment ça marche

- **Capture.** Le thread audio écrit dans un tampon préalloué, sans verrou ni allocation. Quand la
  prise se termine, il confie l'analyse à une tâche de fond.
- **Hauteur.** Algorithme YIN (de Cheveigné et Kawahara, 2002). La fonction de différence est
  calculée par FFT, puis normalisée, et la période est affinée par interpolation parabolique. Un
  filtre médian élimine les sauts d'octave isolés.
- **Notes.** Une note se termine sur un silence, quand la hauteur s'écarte de plus de 0,75 demi-ton
  de sa moyenne pendant 40 ms, ou sur un creux de niveau marqué (réattaque). Sa hauteur est la
  médiane de la courbe, hors attaque et fin.
- **Transposition.** TD-PSOLA. La note est découpée en grains de deux périodes, pris à la même phase
  d'une période à l'autre, puis recollés plus serrés ou plus espacés. La durée ne change pas et
  chaque grain garde sa forme, donc ses formants.
- **Raccords.** Les notes séparées par moins de 100 ms, ou par une simple consonne, sont traitées
  d'un seul tenant, pour que la
  phase du signal reste continue de l'une à l'autre. Deux notes transposées séparément puis fondues
  claqueraient. Après la dernière note d'un groupe, le signal corrigé revient en 60 ms à la hauteur
  et à la phase de l'original, puis un fondu de 10 ms lui rend la main. En conséquence, une note non
  modifiée prise dans un groupe est resynthétisée elle aussi. Elle est identique à l'oreille, mais
  pas au bit près.
- **Notes liées.** Deux notes chantées sans silence entre elles et déplacées d'intervalles
  différents ne passent pas d'un intervalle à l'autre d'un coup : la transposition glisse sur 40 ms
  autour de leur frontière (`JOIN_GLIDE_SECONDS` dans `src/shift.rs`), sans jamais entrer de plus
  d'un quart dans la plus courte des deux. Le glissé que la voix a fait d'une note à l'autre garde
  sa forme au lieu d'être plié en saut. Les notes déplacées du même intervalle ne sont pas touchées.
- **Décalage dans le temps.** Les décalages des notes définissent une correspondance linéaire par
  morceaux entre le temps de la prise et le temps entendu (`TimeMap`). Une note décalée emporte 50
  ms avant et après elle, ou moins quand l'écart avec sa voisine est trop court pour absorber la
  différence en douceur. Le décalage est absorbé plus loin, dans une zone d'au moins 80 ms et du
  double du décalage, où la pente de la correspondance n'est plus 1. PSOLA prend alors chaque grain
  de sortie à l'endroit de la prise que désigne la correspondance, ce qui étire ou resserre le son
  sans changer sa hauteur. Là où la prise n'a pas de hauteur (consonnes, souffles), répéter des
  grains à intervalle régulier transformerait le bruit en bourdonnement métallique. Ces grains sont
  donc lus directement dans la prise et dispersés autour de leur source quand la correspondance
  étire. Une note déplacée sans changement de hauteur est reposée à l'espacement réel de ses
  périodes : elle ressort à l'échantillon près et garde toutes les irrégularités de la voix. Partout
  où la correspondance reste l'identité assez longtemps, les groupes sont séparés et l'original
  n'est pas touché.
- **Consonnes.** Les trames audibles mais sans hauteur (consonnes, souffles) sont tenues à l'écart
  de l'étirement. Dans chaque intervalle étiré de la correspondance, les voyelles et les silences
  prennent tout le décalage tant que cela les laisse entre 60 % et 160 % de leur durée. La zone qui
  absorbe un décalage s'allonge au-delà des consonnes qu'elle rencontre, de 250 ms au plus, et deux
  notes que seule une consonne sépare (moins de 300 ms) sont liées, si bien que ce sont les notes
  qui cèdent et que la consonne voyage telle quelle. Les positions des grains sont tenues en double
  précision. Un passage sans hauteur qui n'est pas étiré ressort donc au bit près, où qu'il soit
  dans la prise.
- **Niveau et grands intervalles.** Des grains reposés plus serrés ou plus espacés ne redonnent pas
  le niveau de la prise. Le niveau de chaque passage transposé est donc mesuré sur quelques périodes
  et ramené à ce qu'il était. Quand une note descend, ses grains se retrouvent écartés les uns des
  autres. Ils sont alors laissés tels quels, en impulsions fenêtrées, au lieu d'être divisés par la
  somme des fenêtres, ce qui ferait réapparaître entre eux les périodes de la prise.
- **Plus de trois demi-tons vers le grave.** Des grains de deux périodes posés à une octave d'écart
  ne se recouvrent plus : la voix se tait entre deux impulsions et sonne comme un robot. Au-delà de
  trois demi-tons vers le grave, la prise est donc séparée par prédiction linéaire (`src/tract.rs`)
  en résonances de la bouche et de la gorge d'un côté, signal qui les excite de l'autre. La
  prédiction est lissée sur 110 Hz, pour que les résonances ne s'accrochent pas aux harmoniques de
  la note. Seule l'excitation est découpée en grains, avec les marques posées sur ses impulsions,
  lues sur quelques périodes voisines. L'excitation reposée à la nouvelle hauteur repasse ensuite
  dans les résonances de l'endroit d'où elle vient, qui continuent de sonner entre les impulsions
  comme dans une voix. Les marques sont ensuite stabilisées contre le bruit de leur lecture : des
  impulsions en avance ou en retard de quelques échantillons rendent une voix rauque.
- **Souffle d'une voix très descendue.** Découpé en grains avec les impulsions, le souffle de la
  voix s'arrêterait entre deux d'entre elles, et une voix qui se tait entre ses impulsions
  bourdonne comme une machine, surtout sur les notes tenues. Ce qui revient à chaque période de
  l'excitation (la moyenne de trois périodes de suite) est donc séparé du reste. Seule cette part
  est reposée à la nouvelle hauteur ; le reste, le souffle, est posé à part en grains courts pris
  un peu avant ou après leur place, pour que ce qu'il garde des périodes de la prise ne s'entende
  pas comme une hauteur. Il est posé 1,8 fois plus fort qu'il n'était, la dose préférée à l'oreille
  sur une vraie prise, que le curseur Souffle de chaque note multiplie par 0 à 2.
- **Timbre d'une voix très descendue.** Une voix qui chante une octave plus bas vient d'une gorge
  plus longue. Avec les résonances laissées en place, on entend une petite gorge aux cordes vocales
  lentes, c'est-à-dire une vieille voix rauque. Au-delà de trois demi-tons vers le grave, les
  résonances suivent donc la hauteur sur une partie du chemin : une octave plus bas, elles
  descendent de 25 %, la dose préférée à l'oreille sur une vraie prise, que le curseur Timbre de
  chaque note multiplie par 0 à 2. La réponse du filtre de prédiction est lue aux fréquences déplacées puis
  ajustée de nouveau, toutes les 5 ms.
- **Dérive et vibrato.** La courbe d'une note est décomposée en hauteur centrale, dérive (double
  moyenne glissante de 250 ms) et vibrato (le reste). Chaque part est dosée, et la transposition
  suit la courbe obtenue trame par trame.
- **Lecture.** Le thread audio remplace l'entrée par la prise corrigée uniquement dans les plages
  des notes déplacées, et il n'attend jamais un verrou. Une correction est calculée par le thread
  d'arrière-plan, pas par l'interface : tant qu'elle n'est pas prête, la prise s'entend comme avant
  la modification, et la barre d'outils le signale quand cela dure. Les corrections demandées
  sont calculées une à la fois, chacune avec les modifications telles qu'elles sont quand vient son
  tour : pendant un geste, les étapes intermédiaires ne sont pas toutes calculées, et un tour qui ne
  trouve rien de changé ne fait que réassembler la prise à partir des groupes de notes déjà calculés.
- **Interface.** La fenêtre est redessinée tant que quelque chose bouge (le curseur de lecture, une
  capture, une correction en cours de calcul, un geste), quand la prise ou son état change, et deux
  fois par seconde sinon, pas à chaque image.

Les seuils sont des constantes en tête de `src/analysis.rs`.

### Tests

```sh
cargo test --lib
```

### Examiner un enregistrement hors ligne

`examples/diagnose.rs` analyse un fichier WAV, le cale sur une grille au tempo donné et affiche,
note par note, la hauteur détectée, le décalage et l'étirement subi. Avec un troisième argument, il
écrit aussi le résultat dans un fichier WAV. Un quatrième argument corrige la hauteur au lieu de
caler la prise : un nombre de demi-tons la transpose en entier, `snap` pose chaque note sur le
demi-ton le plus proche comme « Tout corriger », et `zigzag` monte et descend les notes de deux
demi-tons à tour de rôle, pour entendre les jonctions entre notes liées. C'est le moyen le plus rapide de voir ce que fait le
moteur sur un enregistrement qui sonne mal.

```sh
cargo run --release --example diagnose -- voix.wav 110 sortie.wav
```

### Validation

La version CLAP passe [clap-validator](https://github.com/free-audio/clap-validator) à l'exception
des tests nommés ici. `state-invalid-random` donne au plugin un mégaoctet d'octets aléatoires en guise
d'état. nih-plug lit la longueur annoncée au début de l'état et tente d'allouer autant de mémoire,
ce qui interrompt le processus. Le défaut est dans la bibliothèque et n'apparaît qu'avec un fichier
de projet endommagé. Les trois tests `state-reproducibility-*` sont écartés aussi : depuis juillet
2026 le validateur attend un nouveau parcours des paramètres après le chargement d'un état, que
nih-plug ne demande pas.

```sh
clap-validator validate target/bundled/Tessiture.clap --only-failed \
  --exclude 'state-(invalid-random|reproducibility)'
```

### Intégration continue

`.github/workflows/ci.yml` s'exécute à chaque push et à chaque pull request. Sous Linux x86-64 il
vérifie la mise en forme et les avertissements, lance les tests, crée les plugins, valide la version
CLAP avec clap-validator et met à disposition une archive contenant les deux plugins, le script
d'installation, la licence et les README et les manuels
HTML. Sous Windows x86-64 il lance les tests, crée les plugins, les valide et met à disposition une
archive zip, qui contient `install.bat` : un double-clic copie le plugin CLAP dans
`%LOCALAPPDATA%\Programs\Common\CLAP`, le dossier de l'utilisateur courant, sans droits
d'administrateur (`install.bat vst3` pour le plugin VST3, `install.bat uninstall` pour retirer les
deux). **Personne n'a lancé la version Windows dans un hôte, et ce script n'a jamais été exécuté
sur une machine Windows.** Pousser une étiquette comme `v0.1.0`,
qui doit correspondre à la version de `Cargo.toml`, publie en plus une version avec ces archives et
leurs sommes de contrôle. C'est la version Linux qui décide : si Windows échoue, la version sort
sans son archive. macOS n'est pas compilé.

```sh
git tag v0.1.0
git push origin v0.1.0
```

### Mettre au point l'interface sans hôte

Le binaire autonome accepte une variable d'environnement pour démarrer dans un état donné :

```sh
TESSITURE_DEMO=1     cargo run -- -b dummy   # mélodie de synthèse déjà analysée
TESSITURE_DEMO=arm   cargo run -- -b dummy   # prise armée, capture en cours
TESSITURE_DEMO=empty cargo run -- -b dummy   # aucune prise
TESSITURE_DEMO=edit  cargo run -- -b dummy   # notes déplacées, gamme de la mineur
TESSITURE_DEMO=low   cargo run -- -b dummy   # prise une octave plus bas, transport à l'arrêt
TESSITURE_DEMO=listen cargo run -- -b dummy  # la même, en cours d'écoute depuis le plugin
TESSITURE_NO_HOVER=1 …                       # ignore le pointeur, pour les captures d'écran
```

Sans `-b dummy`, il se branche sur JACK ou ALSA.

### Traduire

Tous les textes de l'interface sont dans `src/i18n.rs`, une structure `Strings` par langue. Pour
ajouter une langue, il faut une variante dans `Lang`, son code dans `ALL`, `code()` et `strings()`,
puis une copie traduite de la structure. Le compilateur refuse une traduction incomplète. Pour
essayer une langue sans changer celle du système :

```sh
LC_ALL=en_US.UTF-8 TESSITURE_DEMO=1 cargo run -- -b dummy
```

La documentation existe en deux fichiers à tenir synchronisés : `README.md` (anglais) et
`README.fr.md` (français).

### À faire

Avant une première publication :

- Renseigner l'adresse du projet et le contact dans `src/lib.rs` (`URL`, `EMAIL`). L'éditeur
  (`r3dlight`) et l'identifiant CLAP (`org.r3dlight.tessiture`) sont fixés. L'identifiant ne doit
  plus changer, sinon les projets existants ne retrouvent plus le plugin.
- Essayer le plugin dans plusieurs hôtes, ainsi que la version VST3, que personne n'a encore
  chargée.
- Régler les seuils de détection et écouter les corrections sur d'autres voix. La qualité n'a été
  mesurée jusqu'ici que sur des signaux de synthèse et sur deux prises d'une voix d'homme.

Idées pour la suite :

- Suivre les changements de tempo et de mesure dans la grille.
- Montrer les notes décalées dans le niveau de la vue d'ensemble.
- Exporter la prise corrigée en fichier WAV depuis le plugin.
- Sélectionner plusieurs notes, et déplacer les frontières d'une note.
- Lire la hauteur avec un suiveur probabiliste (pYIN) pour mieux tenir les notes soufflées et graves.
- Remarquer que l'audio sous une prise a changé depuis sa capture.

## Licence

Tessiture est distribué sous licence **GPL version 3 ou ultérieure**. Le texte est dans
[LICENSE](LICENSE). Ce choix est imposé par l'export VST3, car les liaisons VST3 utilisées par
nih-plug sont sous GPLv3.

## Remerciements

- [nih-plug](https://github.com/robbert-vdh/nih-plug) de Robbert van der Helm, pour le cadre de
  plugin et l'export CLAP et VST3.
- [egui](https://github.com/emilk/egui) et [egui-baseview](https://github.com/BillyDM/egui-baseview)
  pour l'interface.
- [RustFFT](https://github.com/ejmahler/RustFFT) et [realfft](https://github.com/HEnquist/realfft)
  pour les transformées de Fourier.
- A. de Cheveigné et H. Kawahara, « YIN, a fundamental frequency estimator for speech and music »,
  *Journal of the Acoustical Society of America*, 2002.
