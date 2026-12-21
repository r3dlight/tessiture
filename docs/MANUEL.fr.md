<img src="logo.svg" alt="Tessiture" width="230">

# Manuel d'utilisation de Tessiture

*[English version](MANUAL.md)*

Tessiture est un plugin de correction de hauteur pour une voix ou un instrument qui joue une seule
note à la fois. Il enregistre un passage de la piste, y repère les notes et les affiche dans un
piano-roll. Vous les déplacez ensuite à la souris, en hauteur comme dans le temps, et la piste est
rejouée corrigée.

![L'interface de Tessiture avec une prise analysée](tessiture.fr.png)

Ce manuel décrit l'utilisation du plugin. Pour l'installer ou le compiler, voyez le
[README](https://github.com/r3dlight/tessiture/blob/main/README.fr.md#installation).

## Sommaire

1. [En cinq minutes](#en-cinq-minutes)
2. [La fenêtre](#la-fenêtre)
3. [Capturer une prise](#capturer-une-prise)
4. [Lire le piano-roll](#lire-le-piano-roll)
5. [Corriger la hauteur](#corriger-la-hauteur)
6. [Dérive et vibrato](#dérive-et-vibrato)
7. [Placer les notes dans le temps](#placer-les-notes-dans-le-temps)
8. [Couper et fusionner des notes](#couper-et-fusionner-des-notes)
9. [Écouter, comparer, annuler](#écouter-comparer-annuler)
10. [Obtenir une piste corrigée](#obtenir-une-piste-corrigée)
11. [Sauvegarde](#sauvegarde)
12. [Se déplacer dans la vue](#se-déplacer-dans-la-vue)
13. [Aide-mémoire des gestes](#aide-mémoire-des-gestes)
14. [Conseils pour un résultat naturel](#conseils-pour-un-résultat-naturel)
15. [Questions fréquentes](#questions-fréquentes)
16. [Hôtes et systèmes compatibles](#hôtes-et-systèmes-compatibles)
17. [Limites connues](#limites-connues)

## En cinq minutes

1. Posez Tessiture sur la piste de voix et ouvrez sa fenêtre.
2. Cliquez sur **Capturer**, puis lancez la lecture sur le passage à corriger.
3. Arrêtez la lecture. Les notes apparaissent, colorées selon leur justesse.
4. Choisissez la gamme du morceau dans les deux listes de gauche, puis cliquez sur **Tout
   corriger**, ou glissez les notes une à une.
5. Relancez la lecture au même endroit pour entendre la version corrigée.
6. Sauvegardez le projet. La prise et les corrections sont enregistrées avec lui.

## La fenêtre

De haut en bas :

- **Barre du haut.** **Capturer**, **Effacer**, **Annuler**, **Rétablir**, **Original**, **Transposer**, l'état de la prise
  (nombre de notes, durée, ou « Calcul de la correction… » tant qu'une modification est encore en
  cours de calcul et que c'est la version précédente qui s'entend), puis les boutons de zoom **-** et **+**, **Tout voir** et le choix de la
  langue (**FR** / **EN**).
- **Barre d'édition.** La gamme (deux listes, tonique et type), **Tout corriger** pour la hauteur,
  **Tout caler** pour le rythme, chacun avec sa force en pourcentage, puis le bouton **Écouter** et
  la position du curseur de lecture dans la prise.
- **Barre des notes.** La note sur laquelle on agit (ou « Toutes les notes ») et ses quatre
  curseurs : **Dérive**, **Vibrato**, **Timbre** et **Souffle**.
- **Piano-roll.** Le clavier à gauche, la règle du temps en haut avec le curseur de lecture, les
  notes au milieu.
- **Vue d'ensemble.** Toute la prise en miniature. Le cadre montre la partie visible.
- **Barre d'aide.** La légende des couleurs à gauche et, à droite, la position du pointeur ou le
  rappel des gestes possibles.

La fenêtre se redimensionne en glissant la poignée à trois rangées de points de son coin inférieur droit ; le pointeur y prend la forme d'une double flèche. Les bords de la fenêtre de l'hôte, eux, ne la redimensionnent pas. La taille choisie est enregistrée avec le projet.

## Capturer une prise

Tessiture ne lit pas directement les clips du projet. Il enregistre ce qui passe sur la piste
pendant la lecture.

1. Cliquez sur **Capturer**. Le bouton passe au rouge et la prise est armée.
2. Lancez la lecture de l'hôte sur le passage voulu. La forme d'onde défile pendant la capture.
3. Arrêtez la lecture, ou cliquez sur **Arrêter**. L'analyse démarre et les notes s'affichent.

La prise s'arrête aussi d'elle-même si la tête de lecture de l'hôte saute pendant la capture, à la
fin d'une boucle par exemple : une prise est un passage joué d'une traite. La barre du haut affiche
alors « Prise arrêtée par un saut du transport » pendant quelques secondes. Désactivez la boucle, ou
refaites la capture, pour en avoir une plus longue. Si le saut arrive avant que la capture ait duré
un dixième de seconde, rien n'en est gardé, la prise que vous aviez reste, et la barre du haut
affiche « Saut du transport : capture trop courte, ignorée ». Cette détection n'a pas encore été
essayée dans un hôte : si une capture s'arrête sans raison, signalez-le.

À savoir :

- Une prise dure au plus cinq minutes.
- Une nouvelle capture remplace la précédente, avec ses corrections, et ne s'annule pas. Une
  capture de moins d'un dixième de seconde, lancée par erreur, est ignorée : la prise reste.
- **Effacer** oublie la prise et tout ce qui a été fait dessus. **Annuler** ramène le tout, tant
  qu'aucune autre prise n'a été capturée depuis. D'ici là, la prise effacée reste en mémoire.
- La prise est liée à sa position dans le morceau. Si vous déplacez ou modifiez le clip ensuite,
  refaites la capture.
- Placez Tessiture avant les effets de la piste (réverbération, délai), car il a besoin du son le
  plus sec possible pour repérer les notes.

## Lire le piano-roll

Chaque note est dessinée à sa hauteur exacte, si bien qu'une note un peu basse est posée un peu en
dessous de sa ligne.

- **L'épaisseur** suit le niveau sonore.
- **La couleur** indique l'écart à la note juste la plus proche :
  - vert : juste (moins de 8 centièmes de demi-ton environ)
  - ambre : approximatif (autour de 25 centièmes)
  - rouge : faux (40 centièmes et plus)
- **La courbe blanche** montre la hauteur à chaque instant, telle qu'elle sera entendue, vibrato et
  glissements compris.
- **Le contour gris** marque la place d'origine d'une note que vous avez déplacée.
- **L'infobulle**, au survol d'une note, donne son nom, son écart en centièmes, sa durée et les
  déplacements que vous lui avez appliqués.
- **La ligne bleue** est la tête de lecture de l'hôte.

Les noms de notes sont en notation anglo-saxonne (C = do, D = ré, E = mi, F = fa, G = sol, A = la, B
= si) et suivent la convention de Bitwig, où le do central est **C3**.

## Corriger la hauteur

### Choisir la gamme

Les deux listes à gauche de la barre d'édition donnent la tonique et le type de gamme : chromatique,
majeure, mineure, mineure harmonique, pentatonique majeure ou mineure. Les notes de la gamme sont
éclaircies dans la grille, et toutes les corrections automatiques visent ces notes-là. En
**Chromatique**, tous les demi-tons sont permis.

### Corriger d'un coup

**Tout corriger** cale chaque note sur la note de la gamme la plus proche. C'est un bon point de
départ. Écoutez ensuite et reprenez à la main les notes qui ne sont pas tombées où il fallait.

Le pourcentage à côté du bouton règle jusqu'où va la correction. À 100 %, chaque note se pose
exactement sur la note de la gamme. À 50 %, elle fait la moitié du chemin, ce qui garde une part de
l'intonation du chanteur et sonne souvent plus naturel. Glissez le nombre pour le changer, ou
double-cliquez dessus pour saisir une valeur. Chaque clic part de la position actuelle des notes :
deux clics à 50 % les amènent aux trois quarts du chemin.

### Corriger note par note

| Geste | Effet |
|---|---|
| Glisser une note vers le haut ou le bas | La transposer, en la posant sur une note juste de la gamme |
| Alt + glisser | Réglage fin, sans aimantation |
| Double-clic sur une note | La caler sur la note de la gamme la plus proche |
| Clic droit, **Caler sur la gamme** | Même chose, depuis le menu |
| Clic droit, **Remettre comme à l'origine** | Annuler tout ce qui a été fait sur cette note |

### Entendre une note

Quand le transport est à l'arrêt, appuyer sur une note avec la souris la joue seule, telle qu'elle
sonne avec ses corrections. Pendant que vous la glissez vers le haut ou le bas, elle est rejouée à
chaque nouvelle hauteur, ce qui permet de choisir à l'oreille. Une note longue est jouée pendant
deux secondes au plus. Un clic dans le vide la fait taire, et le démarrage du transport aussi,
puisque la note s'entend alors à sa place dans le morceau.

Une note peut être déplacée d'une octave au plus. La transposition conserve la durée de la note et
son timbre, et la voix ne devient pas « nasillarde » en montant.

### Transposer toute la prise

Le bouton **Transposer** de la barre du haut ouvre un menu : **+1 octave**, **−1 octave**,
**+1 demi-ton**, **−1 demi-ton**. Toutes les notes bougent ensemble, et chacune garde la correction
qu'elle avait déjà. Chaque choix s'annule d'un clic sur **Annuler**, et plusieurs demi-tons
s'obtiennent en rouvrant le menu.

Un choix est grisé quand il emmènerait une note trop loin : une note ne s'éloigne pas de plus d'une
octave et un demi-ton de sa hauteur d'origine. Les respirations et les consonnes sans hauteur
restent telles quelles.

Vers le grave, une octave entière tient sa hauteur mais peut encore s'entendre comme un
traitement : les curseurs **Timbre** et **Souffle** servent à l'ajuster à l'oreille (voir plus
bas). Vers l'aigu, une octave peut laisser par endroits une trace de l'octave d'origine (voir les
limites connues).

## Dérive et vibrato

Une note chantée n'est jamais une ligne droite. Tessiture distingue trois choses dans sa courbe : sa
hauteur centrale, sa **dérive** (la note qui monte ou descend peu à peu) et son **vibrato**
(l'ondulation rapide). Les deux curseurs règlent ce qu'on garde des deux dernières. À **100 %**, la
note reste telle qu'elle a été chantée, et à **0 %** la dérive ou le vibrato disparaît.

Les curseurs agissent sur la note sélectionnée (cliquez dessus), ou sur **toutes les notes** quand
aucune n'est sélectionnée (cliquez dans le vide pour désélectionner). La courbe blanche montre le
résultat avant même de l'écouter.

### Timbre et souffle d'une note très descendue

Une voix descendue de plus de trois demi-tons ne sonne naturelle que si deux choses la suivent :
son timbre et son souffle. Deux curseurs les dosent, de **0 %** à **200 %**. À **100 %**, ils sont
au réglage par défaut, choisi à l'oreille sur une vraie voix.

- **Timbre.** À quel point les résonances de la voix descendent avec la note. Vers **0 %**, la voix
  garde son timbre d'origine, plus fin, et peut sonner comme une voix âgée et rauque. Vers
  **200 %**, elle devient plus sombre et plus large.
- **Souffle.** La quantité de souffle laissée entre les impulsions de la voix. Vers **0 %**, le son
  est plus net mais plus synthétique, surtout sur les notes tenues. Vers **200 %**, la voix est
  plus voilée.

Comme les deux autres, ces curseurs agissent sur la note sélectionnée, ou sur toutes les notes
quand aucune n'est sélectionnée. Ils sont grisés tant qu'aucune de ces notes n'est descendue de
plus de trois demi-tons : sur les autres, ils ne s'entendraient pas. Le résultat se calcule quand
vous relâchez le curseur, et peut prendre quelques secondes sur une longue prise.

## Placer les notes dans le temps

Glisser une note **vers la gauche ou la droite** l'avance ou la retarde, d'une demi-seconde au plus.

- Un geste est soit une transposition, soit un décalage, et c'est son premier mouvement qui décide.
  Une note ne glisse pas dans le temps pendant que vous l'accordez, et ne change pas de hauteur
  pendant que vous la décalez.
- Une note entourée de silence se déplace entière et garde sa durée. C'est le silence autour qui
  s'étire ou se resserre.
- Les notes qui se touchent partagent leurs frontières. Une note prise dans une phrase se déplace
  entière elle aussi, pendant qu'une voisine s'allonge et que l'autre raccourcit.
- Les consonnes et les souffles ne sont pas étirés. Ils voyagent avec les notes, et ce sont les
  voyelles et les silences qui cèdent.
- L'infobulle indique « avancée de » ou « retardée de » tant de millisecondes.

### La grille de tempo

Dès que l'hôte a communiqué son tempo, la règle du haut compte les **mesures** et les lignes
verticales suivent les mesures, les temps et leurs divisions. Pendant le glisser, le début de la
note se pose sur la ligne la plus proche, ou revient là où il a été chanté si c'est plus près. La
ligne sur laquelle la note est posée s'allume en bleu.

- La grille s'affine avec le zoom, jusqu'à la double croche, donc zoomez pour caler plus finement.
- Tenez **Alt** pour placer la note librement, sans aimantation.
- Tant que l'hôte n'a pas donné son tempo, la règle reste en secondes et il n'y a pas d'aimantation.

### Tout caler d'un coup

**Tout caler** pose le début de chaque note sur la ligne la plus proche de la grille affichée.
Choisissez d'abord le zoom, puisque c'est lui qui fixe la finesse de la grille.

- Le pourcentage à côté du bouton règle jusqu'où vont les notes. À 100 %, chaque début se pose sur
  sa ligne. À 50 %, il fait la moitié du chemin : le rythme se resserre mais reste humain, ce qui
  est souvent le meilleur choix sur une voix.
- Une note à plus d'une demi-seconde de toute ligne reste où elle est.
- Dans une phrase chantée d'un seul souffle, une note ne gagne ni ne perd jamais plus d'un cinquième
  de sa durée. Une courte note de passage suit donc ses voisines au lieu de sauter sur sa propre
  ligne, ce qui l'écraserait ou l'étirerait avec un son robotique. Certaines notes d'une phrase
  peuvent alors se poser près de leur ligne, pas exactement dessus. Glissez-les à la main si vous
  les voulez plus près.
- **Annuler** revient sur toute l'opération, et chaque note peut encore être déplacée à la main
  ensuite.

## Couper et fusionner des notes

La détection se trompe parfois. Deux notes liées sont vues comme une seule, ou une note tenue est
coupée en deux. Le menu du **clic droit** sur une note corrige cela.

- **Couper ici** coupe la note à l'endroit du clic. Chaque moitié garde les réglages de la note et
  se déplace ensuite seule.
- **Fusionner avec la précédente** / **avec la suivante** réunit deux notes séparées par moins de
  150 ms. La note obtenue prend la hauteur de la plus longue des deux.

Couper ou fusionner ne change pas le son tant que vous ne déplacez rien.

## Écouter, comparer, annuler

- **Écouter dans le morceau.** Relancez la lecture de l'hôte sur le passage capturé. Tessiture
  remplace le son de la piste par la version corrigée, uniquement à l'endroit des notes modifiées.
  Le reste passe tel quel. Le curseur de lecture suit alors la tête de lecture de l'hôte.
- **Écouter depuis le plugin.** Quand l'hôte est à l'arrêt, le bouton **Écouter** joue la prise
  seule à partir du curseur de lecture, sans rien lancer dans l'hôte, et **Arrêter** l'interrompt
  en laissant le curseur sur place. Pour revenir en arrière ou aller en avant, cliquez ou glissez
  dans la règle du temps, en haut du piano-roll : le curseur s'y place, et le son le suit si
  l'écoute est en cours. Un double-clic dans la règle lance l'écoute de cet endroit. Une
  correction faite pendant l'écoute s'entend dès qu'elle est calculée, sans perdre la place. Le
  démarrage de l'hôte arrête cette écoute. Un plugin ne peut pas déplacer la tête de lecture de
  l'hôte : pendant que l'hôte joue, c'est donc lui qui mène et la règle ne déplace rien.
- **Original.** Tant que ce bouton est allumé, vous entendez la prise sans les corrections. Il sert
  à comparer, pensez donc à l'éteindre.
- **Annuler** revient sur la dernière modification, y compris une découpe, une fusion, un « Tout
  corriger » ou un **Effacer**. Vous pouvez annuler plusieurs fois de suite : les cent dernières
  modifications sont gardées.
- **Rétablir** refait ce qui vient d'être annulé, jusqu'à ce que vous changiez autre chose.

## Obtenir une piste corrigée

Tessiture corrige pendant la lecture. Pour figer le résultat dans un fichier audio, faites un
*bounce* de la piste dans l'hôte, en prenant le signal **après** les périphériques.

Dans Bitwig Studio, faites un bounce « Pre-Fader » ou « Post-Fader » (pas « Pre-FX »), ou « Bounce
in Place ». Trois points à vérifier avant de lancer le bounce :

- Le bounce couvre le passage capturé, à la même position.
- Le bouton **Original** est éteint.
- La capture n'est pas armée.

## Sauvegarde

La prise et toutes les corrections sont enregistrées dans le projet de l'hôte, à chaque sauvegarde
du projet, et retrouvées à sa réouverture. Chaque exemplaire du plugin garde sa propre prise, vous
pouvez donc en poser un par piste.

- Tessiture signale à l'hôte que le projet a changé après chaque correction, mais que l'hôte propose
  alors de sauvegarder dépend de lui. Dans le doute, **sauvegardez vous-même** après avoir
  travaillé.
- La prise occupe environ 6 Mo par minute dans le projet.
- Si le projet est rouvert à une autre fréquence d'échantillonnage, la prise est abandonnée et il
  faut la refaire.

## Se déplacer dans la vue

| Geste | Effet |
|---|---|
| Molette | Défiler en hauteur |
| Maj + molette | Défiler dans le temps |
| Ctrl + molette | Zoomer dans le temps, autour du pointeur |
| Ctrl + Maj + molette | Zoomer en hauteur |
| Glisser dans le vide | Déplacer la vue |
| Double-clic dans le vide, ou **Tout voir** | Recadrer sur toute la prise |
| Boutons **-** et **+** | Dézoomer et zoomer dans le temps |
| Clic ou glisser dans la vue d'ensemble | Aller à cet endroit |

## Aide-mémoire des gestes

| Sur une note | Effet |
|---|---|
| Clic | Sélectionner (pour les curseurs Dérive, Vibrato, Timbre et Souffle) |
| Glisser vers le haut ou le bas | Transposer, avec calage sur la gamme |
| Glisser vers la gauche ou la droite | Avancer ou retarder, avec aimantation sur la grille de tempo |
| Alt + glisser | Même geste, sans aimantation |
| Double-clic | Caler sur la gamme |
| Clic droit | Menu : couper, fusionner, caler, remettre comme à l'origine |

| Dans la règle du temps | Effet |
|---|---|
| Clic ou glisser | Placer le curseur de lecture ; pendant l'écoute, le son le suit |
| Double-clic | Écouter la prise depuis cet endroit |

| Au clavier | Effet |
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

## Conseils pour un résultat naturel

- **Corrigez peu.** Une note verte n'a pas besoin d'être touchée. Commencez par les rouges.
- **Gardez du vibrato et de la dérive.** Les deux curseurs à 0 % donnent une note parfaitement
  droite, à l'effet « robot ». Descendez par paliers (70 %, 50 %) et écoutez.
- **Préférez les petits intervalles.** Tessiture est fait pour rattraper une note un peu fausse, pas
  pour réécrire une mélodie. Au-delà de deux ou trois demi-tons, le son se dégrade.
- **Vérifiez le découpage avant de corriger.** Une note mal coupée se corrige mal, alors coupez ou
  fusionnez d'abord et transposez ensuite.
- **Décalez par petites touches.** Quelques dizaines de millisecondes suffisent le plus souvent à
  remettre une note en place.
- **Les notes liées restent liées.** Quand deux notes chantées dans le même souffle sont déplacées
  de quantités différentes, la correction glisse de l'une à l'autre en 40 ms environ autour de leur
  frontière au lieu de sauter : le passage que la voix a fait d'une note à l'autre est conservé.
- **Comparez souvent** avec le bouton **Original**.

## Questions fréquentes

**Je n'entends pas mes corrections.** Vérifiez que **Original** est éteint, que la lecture passe
bien sur le passage capturé, et que le clip n'a pas été déplacé depuis la capture.

**Aucune note n'apparaît après la capture.** La capture ne démarre qu'avec la lecture de l'hôte, et
il faut du signal sur la piste à cet endroit. Un son polyphonique (accords, plusieurs voix) n'est
pas reconnu.

**Les notes sont mal découpées.** Utilisez **Couper ici** et **Fusionner** dans le menu du clic
droit.

**La règle est en secondes, pas en mesures.** L'hôte n'a pas encore donné son tempo au plugin.
Lancez la lecture un instant.

**Les lignes de la grille ne tombent pas sur celles de l'hôte.** La grille suppose un tempo et une
mesure constants sur la durée de la prise et ne suit pas une automation de tempo.

**Puis-je l'utiliser sur plusieurs pistes ?** Oui. Chaque exemplaire du plugin a sa propre prise et
ses propres corrections, toutes sauvegardées avec le projet.

**Comment changer de langue ?** Avec le bouton **FR** / **EN** en haut à droite. Le choix est
enregistré avec le projet.

## Hôtes et systèmes compatibles

Tessiture est un plugin CLAP et VST3, donc en principe il tourne dans tout hôte qui charge l'un de
ces formats. **Seule la version CLAP dans Bitwig Studio sous Linux a réellement été essayée**. Tout
le reste, ci-dessous, se déduit des formats acceptés par chaque hôte et reste à vérifier. Les
retours sont bienvenus.

**Systèmes d'exploitation**

- **Linux x86-64** est le seul système testé. Il faut X11 ou XWayland.
- **Windows et macOS** sont pris en charge par la bibliothèque sur laquelle le plugin est construit
  (nih-plug), et le code n'a rien de spécifique à Linux, mais il n'y a jamais été compilé ni lancé.
  Il faut le compiler sur chaque système. Sur macOS, il faut aussi signer le plugin pour qu'il se
  charge sans avertissement.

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

## Limites connues

- Une seule note à la fois, donc ni accords ni polyphonie.
- La plage de détection va de 65 Hz à 1100 Hz environ (du do grave d'une basse au contre-ut d'une
  soprano).
- La hauteur d'une prise stéréo est lue sur le mélange de ses deux canaux, et les deux canaux
  reçoivent la même correction. Cela convient à une voix en stéréo, pas à deux sources différentes
  à gauche et à droite.
- La vue d'ensemble montre la forme d'onde de la prise d'origine, pas celle des notes décalées.
- Monter une note de près d'une octave peut laisser une trace de l'octave d'origine. Jusqu'à une
  octave vers le grave, la hauteur et le niveau tiennent, mais une octave entière peut encore
  s'entendre comme un traitement.
- Le plugin est jeune, et la qualité de la correction a surtout été mesurée sur des sons de
  synthèse et sur une seule voix. Les retours sur d'autres voix sont les bienvenus.
