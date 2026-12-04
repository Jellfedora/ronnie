# Migration de Ronnie vers GPUI (style « Verre »)

Décidée le 2026-12-03. Branche `gpui`, main gelé jusqu'à la bascule.
Règle : **rien ne se perd**. Une ligne ne se coche qu'une fois refaite en GPUI **et** vérifiée à l'écran.
Un doute sur un comportement = une question, pas un choix silencieux.

Décisions :
- les trois systèmes (macOS, Windows, Linux X11/Wayland) à la bascule ; la CI teste Windows et Linux (pousser la branche : demander avant) ;
- les thèmes spéciaux ne sont **pas** refaits maintenant (voir § Thèmes) ;
- ⌘ K ouvre la palette, l'effacement du terminal passe à ⌘ ⇧ K (toujours modifiable dans Raccourcis) ;
- maquettes de référence : canevas « Verre » (Local, SSH, BDD, Notes, Suivi, Paramètres) ; essai technique : `../ronnie-gpui-essai`.

## Architecture

- **Le cœur reste** (≈ 40 % du code, à la racine de `src/`) : ssh, sftp, db, mssql, config, track, projects, recap,
  claude, update, i18n, mailbox, health, sysmon, procs, node, envs, drive, subsonic, voice, media_keys, askpass,
  putty, outlook, worklog, awake, notify, log, screens, openwith, start_menu, floor, shell, eta, winproc.
- **Ce qui le lie à egui** est à défaire d'abord (phase 0) :
  - `egui::Context` passé aux threads pour réveiller l'interface (askpass, claude, db, mssql, health, envs, mailbox,
    node, procs, sftp, ssh, sysmon, update…) → un petit trait `Waker` (`fn wake(&self)`), implémenté en egui
    aujourd'hui, en GPUI ensuite ;
  - `egui::Color32` dans config/ssh/theme → un type couleur à nous (sérialisé pareil : les configs existantes se relisent) ;
  - `egui::Modifiers` / `Key` / `KeyboardShortcut` dans `config::Shortcut` → parse vers un type neutre, converti
    en `gpui::Keystroke` ; mêmes chaînes « Cmd+Shift+T » dans le JSON ;
  - `pane.rs` (arbre des splits) : garder l'arbre, sortir le dessin.
- **Terminal** : alacritty_terminal + portable-pty restent ; seul `terminal/render.rs` (+ boxdraw, liens, sélection,
  souris) est réécrit en éléments GPUI (texte par runs, déjà prouvé dans l'essai).
- **src/app** (≈ 56 000 lignes egui) : réécrit en vues GPUI (`Entity` + `Render`), module par module.
- Fenêtres : plusieurs fenêtres (⌘ N), fenêtre des logs d'un projet, menu macOS (`menu.rs`, muda → menus GPUI ou
  muda gardé), glisser hors de la fenêtre (`dragout/*` : à rebrancher sur les fenêtres natives de GPUI).

## Phases

0. Cœur détaché d'egui (Waker, couleurs, raccourcis) — Ronnie egui doit toujours compiler et passer `cargo test`.
1. Squelette Verre : fenêtre, fond, île latérale, îlot d'état, dock, onglets, panes partagés, terminal complet.
2. Local au complet : profils, barre de profils, arbre de fichiers, git, éditeur, Claude, Node.
3. SSH : hôtes, groupes, fichiers SFTP, santé, upload, Claude SSH.
4. Bases de données.
5. Notes, Suivi, Musique, Dev (Node, PHP/nginx, mails, processus), Projets PHP.
6. Paramètres, sauvegarde, mises à jour, accueil, visite guidée, cloche, toasts, palette ⌘ K.
7. Extérieur de la fenêtre : bouton Claude Teams/Outlook, dictée, touches multimédia.
8. Windows + Linux (CI), parité finale, bascule (release, changelog).

## Avancement (branche `gpui`, `ronnie --gpui`)

Refait en GPUI, pas encore coché (vérifié à l'écran = rendu seulement, les interactions restent à essayer) :
- Coquille Verre : fond Aurore/Braise/Océan, île (Local/SSH/BDD, groupes, onglets), en-tête (CPU/RAM, cloche, palette ⌘ K), dock ;
  plusieurs fenêtres (⌘ N), session et onglets fermés partagés, fenêtre restaurée.
- Terminal : rendu complet (box drawing, liens, sélection, souris, IME), recherche ⌘ F / ⌘ R, barre du pane et son menu,
  splits, zoom, commandes de démarrage, relancer/reconnecter, clignotement d'un pane quand une commande y échoue.
- Paramètres : toutes les pages (rendu vu à l'écran le 2026-12-03 : Claude, Apparence, Musique, Sauvegarde, Config, Journal,
  À propos, Nouveautés). Champ texte multiligne maison (`ui/textarea.rs`).
- Démarrage comme egui (instance unique qui écrit, config illisible jamais écrasée, historiques nettoyés, crochets Claude),
  config.json modifié ailleurs repris, garde de fermeture (pane, onglet, fenêtre, ⌘ Q).
- Mises à jour (carte dans l'île, À propos, redémarrage), sauvegarde automatique, export/import, réinitialisation,
  questions au lancement (mémoire commune Claude, sauvegarde).
- Avis : commande finie/échouée hors de vue, toasts (position réglable), cloche, notifications système, erreurs en toast.
- Pilotage par Claude : panes, run, tab, type, keys, cd, output, node, rename, close, show pane, profile, ssh ;
  événements Claude Code (fini, attend). Projets PHP : répondent « pas encore » jusqu'à leur phase.

- Île : menus des profils, hôtes et groupes (modifier, renommer, dupliquer, déplacer, supprimer, sous-groupes),
  menu « + » (nouvel hôte, groupe, imports ~/.ssh/config et PuTTY), tout fermer ; éditeurs de profil et d'hôte SSH
  (vus à l'écran le 2026-12-03) ; un onglet nommé devient un profil.
- Barre du pane : bouton Claude (conversations, comptes, renommer, supprimer), usage Claude, GitHub/GitLab, menu Node.
- Terminal : garde « Are you sure, warrior? », « ronnie » (vidéo, sans le spectacle), suggestions de chemins,
  fichiers déposés ou collés depuis le Finder (chemins tapés), Tab entre les champs des dialogues.

- Écran de démarrage refait (demandé le 2026-12-03, choix « Verre qui se forme ») : le fond s'allume, une vitre
  glisse au centre, « Ronnie » s'y grave lettre par lettre, un reflet passe, version et « fait avec ♥ par … », puis
  la vitre s'efface (2,5 s ; un clic ou une touche le passe ; réglage Démarrage respecté).
- Île, vue Local : bascule Terminaux / Fichiers / Git. Fichiers : arbre du dossier de l'onglet, recherche (dans un
  dossier aussi), nouveau fichier/dossier, renommer, supprimer, ouvrir avec, copier le chemin, racine au choix.

- Éditeur de fichiers (onglet local) : bande « Terminaux · fichier × », numéros de ligne, couleurs, annuler,
  Tab / ⇧ Tab / Entrée indentés, ⌘ /, ⌃ K / ⌃ U, ⌥ ↑ ↓, ⌥ ⇧ ↑ ↓, recherche et remplacement (⌘ F, ⌘ ⌥ F, ⌘ G),
  aller à la ligne (⌘ L), ⌘ S avec conflit (écraser / recharger), fermeture qui demande si non enregistré,
  CRLF et BOM gardés, ⌘ E fichier ↔ terminaux. Vu à l'écran le 2026-12-03 (saisie pas encore essayée).

- Git dans l'île (onglet local) : dépôt du dossier ou dépôts d'un dossier (repliables, un ouvert seul),
  branche avec menu (filtrer, changer, suivre une branche distante, créer), fetch, avance/retard, fichiers
  modifiés, historique (recherche, « charger plus », commit ouvert : message, auteur, hash à copier, fichiers),
  diff côte à côte au centre derrière la bande (couleurs, ↑ ↓ entre changements, séparation glissable,
  barres de défilement latéral, carte du fichier cliquable). Issues et PR (gh / glab) : listes filtrées et
  cherchables, fiche au centre (commentaires, fermer / rouvrir, nouvelle issue ; PR : vérifications,
  approuver, fusionner avec confirmation, récupérer la branche, fichiers comparés). Vu à l'écran le
  2026-12-03 (diff, historique, liste des PR) ; fiche d'issue et de PR pas encore vues (aucune ouverte).

- Île : glisser-déposer des profils / hôtes / connexions (vers une autre place ou un autre groupe), des groupes
  (avant un autre, ou dedans) et des onglets (réordonnés) ; sélection multiple ⌘ / ⇧ (glissée ou « Déplacer
  N vers ») — remplace la barre de profils d'egui. Écrit le 2026-12-03, pas encore essayé à la main.
- Issues / PR : texte des commentaires sélectionnable (`ui/selecttext.rs` : glisser, double-clic = mot, triple = tout,
  ⌘ C ou clic droit pour copier) ; éditeur : retour à la ligne.

- Gestionnaire de fichiers SSH (phase 3) : la logique sort d'egui dans `files/` (sans interface : transferts, file,
  conflits, déplacer/copier, compresser/extraire, permissions, tailles, recherche, promesses vers le Finder), testée.
  Vue GPUI `ui/shell/sftpview.rs` : l'onglet SSH bascule Terminal ↔ Fichiers (⌘ E, bande, icône de la barre du pane),
  deux côtés ce Mac / serveur qui suit le dossier du terminal, chemins tapés avec complétion (Tab), tri, sélection
  (⌘ / ⇧, lasso, ⌘ A), double-clic, menus contextuels complets, dialogues (renommer, nouveau, supprimer, conflit,
  déplacer vers, permissions), glisser d'un côté à l'autre, depuis et vers le Finder, recherche (⌘ F), clavier,
  file des transferts avec progression, séparations glissables, reconnexion. Fichiers distants ouverts dans l'éditeur
  (enregistrés sur le serveur, rechargés). Rendu vu à l'écran le 2026-12-03 des deux côtés (connecté à un vrai serveur,
  dossier listé avec tailles, dates, droits) ; clics et glisser pas encore essayés à la main.
  Fenêtre de test : `RONNIE_GPUI_EDITOR=sftp RONNIE_GPUI_HOST="<nom de l'hôte>"`, et `RONNIE_GPUI_FRONT=1` pour qu'elle
  passe devant sans prendre le clavier (sinon, cachée, elle ne se redessine pas).
- Questions ssh dans la fenêtre (`ui/shell/sshprompt.rs`) : mot de passe ou question du serveur pour le SFTP,
  clé d'hôte inconnue pour tout ssh (empreinte, « Message de ssh » dépliable, faire confiance / annuler).
  Dialogues vus à l'écran le 2026-12-03 (hooks `RONNIE_GPUI_EDITOR=hostkey|password`).
- Visionneuse des gros fichiers (cœur `files/viewer.rs`, vue `ui/shell/fileviews.rs`) : lecture par morceaux, couleurs,
  recherche dans tout le fichier (⌘ F, ⌘ G, Aa), suivre la fin, aller à la fin, barre de défilement, copier la ligne,
  « Modifier » si assez petit. Aperçu des images d'un dossier : ajusté / 1:1, double-clic, ⌘ + molette, glisser,
  ← → entre les images, renommer, supprimer (l'image suivante prend sa place). Vus à l'écran le 2026-12-03
  (image locale, fichier lu sur le serveur ; `RONNIE_GPUI_OPEN=view:<nom>|image:<nom>|local:…`).
- Arbre de l'île : un gestionnaire de fichiers local caché fait ce que demandent ses menus (déplacer, dupliquer,
  compresser, extraire, permissions, taille des dossiers affichée sur la ligne), avec ses dialogues par-dessus la
  fenêtre ; glisser-déposer dans l'arbre (⌥ copie), depuis le Finder (copié), vers le Finder ; un dossier fermé
  tenu sous un glisser s'ouvre. Vus à l'écran le 2026-12-03 : taille, dialogues déplacer et permissions
  (`RONNIE_GPUI_EDITOR=files RONNIE_GPUI_TREE_OP=sizes:<chemin>|move:…|chmod:…`) ; glisser pas encore essayé.
- Santé des serveurs SSH (`ui/shell/health.rs`, cœur `health.rs` inchangé) : surveillés pour toutes les fenêtres,
  badge CPU / RAM / disque le plus plein dans la barre du pane (couleur selon le pire, estompé sans nouvelles,
  infobulle complète : charge, cœurs, mémoire, chaque disque, depuis quand allumé), disque à 90 % dit une fois
  (toast ou notification système), connexion refusée réessayée à la reconnexion. Vu à l'écran le 2026-12-03.
- Claude Code sur un serveur SSH (`ui/shell/sshclaude.rs`, cœur `sshclaude.rs` sorti de `app/` sans changement) :
  bouton Claude de la barre d'un pane SSH, installé au besoin, lancé dans le dossier du shell sans laisser de
  conversation sur le serveur ; les conversations rapatriées sont listées pour être reprises, comme en local. Bouton
  vu à l'écran le 2026-12-03 ; pas lancé (pour ne rien installer sur le serveur de test).
- Envoi vers un serveur (`ui/shell/upload.rs`) : image ou fichiers collés dans un pane SSH (image dans /tmp),
  fichiers du Finder déposés dessus (dans le dossier du shell, `~` développé), envoyés par une session SFTP à part,
  puis leurs chemins tapés à l'invite. Vu le 2026-12-03 : fichier envoyé dans /tmp, chemin tapé
  (`RONNIE_GPUI_UPLOAD=<fichier>` avec le crochet `sftp`) ; coller et déposer à la main pas encore essayés.

- Bases de données (`ui/shell/dbpage.rs`, `dbgrid.rs`, `dbsql.rs`, `dbdialogs.rs`, `dbobjects.rs` ; cœur sans egui
  `dbview/` copié de `app/dbview*`, `app/sql.rs`, `app/sqlcomplete.rs`) : un onglet de connexion s'ouvre sur sa vue
  (⌘ E ou « Terminal » pour son terminal) : arbre des bases filtré, page d'une base (tables cherchées, cochées pour
  vider/supprimer, export/import .sql avec progression), contenu paginé et trié avec la requête au-dessus, édition
  des cellules en place ou en fenêtre, NULL, insertion Valeur/NULL/Défaut, structure (colonnes, index, clés, CREATE),
  onglets SQL (coloration, mise en forme ⌘ ⇧ F, complétion ⌃ Espace, historique), résultats en CSV, comptes et
  droits, procédures/fonctions/déclencheurs en formulaire ou en SQL, exécutés avec leurs paramètres ; chaque
  modification relue avant envoi si le réglage le demande. Vu à l'écran le 2026-12-03 sur une MariaDB jetable
  (`RONNIE_GPUI_DB=<connexion>`, `RONNIE_GPUI_DB_OPEN=table:shop/customers;dialog:insert;set:name=…;ok;ok`) :
  tables, contenu, structure, SQL exécuté, procédure en formulaire, déclencheur en SQL, fenêtres d'exécution,
  d'insertion, de colonne, de nouvelle table et de compte, ligne insérée pour de bon. Pas encore essayés à la
  main : double-clic d'une cellule, tri, complétion, export. Le serveur local de Ronnie (démarrer/arrêter depuis la
  barre), l'import WAMP et les imports Local/.sql viennent avec les Projets PHP (phase 5).
- Connexions aux bases (`ui/shell/dbconn.rs`) : éditeur (MariaDB/MySQL ou SQL Server, adresse et port qui suit le
  serveur, tunnel SSH par un hôte enregistré, utilisateur, mot de passe dans le trousseau, certificat accepté pour
  SQL Server, base par défaut, couleur, test de connexion), double-clic ou menu « Modifier », « Dupliquer » (avec le
  mot de passe), « Déplacer vers », « Supprimer » ; « + » de la liste BDD, carte « Base locale détectée » quand la
  liste est vide. Une vue ouverte se reconnecte avec les nouveaux réglages. Vu le 2026-12-03 : éditeur sur une
  connexion, test réussi (`RONNIE_GPUI_EDITOR=dbconn`, `RONNIE_GPUI_DB_EDIT=<nom>`, `RONNIE_GPUI_DB_TEST=1`).

- 2026-12-04, à l'essai de l'utilisateur : pane glissé par sa barre (échange, à côté d'un autre, à côté de tous ; zone
  éclairée), disque le plus plein dans l'en-tête (détail au survol), logo GitLab, liste des conversations Claude tenue
  dans la fenêtre, bouton Fichiers d'un pane ouvrant l'arbre là où il est, icône PHP du dock, boutons de fenêtre macOS
  dessinés par Ronnie (ceux du système dépassaient de la barre de titre), tour obligatoire au 1ᵉʳ lancement de la v3
  (« Ronnie fait peau neuve »), écran de démarrage en verre brisé (~4 s).

Écarts connus, à reprendre :
- Éditeur : les gros fichiers (> 1 Mo) passent par le même éditeur, sans couleurs ni retour à la ligne au-delà de 2 Mo. Le retour
  à la ligne (bouton de l'en-tête) coupe après un espace, en colonnes de chasse fixe.
- Arbre de fichiers, glisser-déposer : la cible n'est que la ligne survolée (egui éclairait tout le dossier et
  montrait « Copier nom → dossier » près du pointeur) ; la liste ne défile pas seule près des bords pendant un glisser.
- Fichiers SSH, pas encore : défilement auto du lasso près des bords ; zoom de l'aperçu au pincement (⌘ + molette
  seulement, GPUI n'a pas de pincement).
- Spectacle de « ronnie » (éclairs, flammes) : avec les effets spéciaux, plus tard.
- Logo GitHub blanc : invisible sur un fond clair.
- Projets PHP : les sélecteurs de dossier ne s'ouvrent pas dans `C:\wamp64\www` ni dans le dossier des projets, et
  celui du .sql ne filtre pas (.sql/.gz/.zip) : GPUI ne prend ni dossier de départ ni filtre. Sur une carte étroite,
  l'étiquette qui ne tient pas est coupée (egui la sautait).
- « Parcourir… » de l'éditeur d'hôte ne s'ouvre pas dans ~/.ssh (GPUI ne prend pas de dossier de départ).
- Pas de zoom global de l'interface (GPUI n'a pas d'échelle) ; curseurs remplacés par − / +. ⌘ + / − / 0 changent
  la taille du texte des terminaux, comme ⌘ ⌥ + / − / 0 (choix validé le 2026-12-04).
- Gestionnaire de fichiers « dans sa propre fenêtre » : une nouvelle fenêtre ouverte sur l'onglet du serveur, fichiers
  affichés (son terminal avec), ou, en local, sur l'arbre de la colonne de gauche ; egui ouvrait le gestionnaire seul.
- Demande d'attention sous Wayland : rien (GPUI ne donne pas xdg-activation).

- Notes (dock ✎, ⌘ ⇧ N) : cœur sans egui (`src/notes/` : stockage, actions, Markdown, mise en page, tests), éditeur
  maison rendu en direct (`ui/noteedit.rs` : marques cachées hors des lignes éditées, puces, cases à cocher, citations,
  règles, blocs de code, tableaux édités cellule par cellule, images, pièces jointes, IME, annuler), page
  (`shell/notespage.rs` : barre de mise en forme avec débordement en menu, nettoyage par Claude et retour arrière,
  Rendu/Markdown, recherche, liste par dates, menus, glisser une note vers un dossier, dépôt de fichiers), dossiers
  dans l'île, notes de Claude (`ronnie note`, `show note`), récap de la semaine (`shell/recap.rs`, « Écrire aujourd'hui »).
  Vu à l'écran le 2026-12-03 : rendu, mode Markdown, cellule éditée, corbeille, suite de liste à Entrée, écrit sur disque.
  Pas encore essayé à la main : glisser-déposer, nettoyage Claude, images collées.
- Suivi (dock ⏱) : données partagées par les fenêtres (`shell/trackdata.rs` : appels en fil, liste relue toutes les 20 s
  page ouverte, 5 min sinon, images des descriptions, fichiers joints), page (`shell/trackpage.rs` : cartes par client,
  vue Tâches filtrée par client, projet, état, mots et par les valeurs des colonnes, projet en onglets Aperçu, Temps
  passé par jour avec filtres et export CSV, Devis avec tâches et sous-tâches, Compteurs, Claude), fenêtres
  (`shell/trackforms.rs` : nouveau projet, reprise des profils par groupe, réglages, temps passé, devis, compteur, tâche
  prévue, calendrier sous chaque date, pièces jointes choisies, déposées ou collées), descriptions en Markdown avec
  l'éditeur des notes en version compacte (cases cochables en lecture), onglet Claude (`shell/trackchat.rs`), projets
  dans l'île. Vu à l'écran le 2026-12-03 : cartes, vue Tâches, aperçu, temps passé, devis déplié, compteurs, fenêtres
  temps passé (envoyée et enregistrée), tâche, réglages, calendrier. Pas encore essayé à la main : conversation Claude,
  pièces jointes, export CSV.
- Musique (dock ♫) : moteur de egui repris tel quel dans `shell/musicdata.rs` (radio par genre, coups de cœur
  mélangés, album, liste ; lecture pendant le téléchargement, morceau suivant préchargé, précédent, saut dans le
  morceau, scrobble, touches multimédia et « en cours de lecture »), partagé par les fenêtres ; page bibliothèque
  (`shell/musicpage.rs` : accueil en rangées, albums par ordre avec suite chargée en défilant, artistes, coups de cœur,
  playlists, recherche ⌘ F, album/artiste/playlist ouverts, lire, aléatoire, cœurs), places et radio dans l'île (liste
  des genres et des coups de cœur), carte de lecture en bas de l'île (pochette → album, cœur, genre, boutons, barre
  cliquable ou glissée, molette = volume). Vu à l'écran le 2026-12-03 contre un faux serveur Subsonic local :
  accueil, albums, artistes, album, coups de cœur, recherche, carte en lecture, liste des genres.
- Dev (dock </>) : données partagées (`shell/devdata.rs` : versions installées et publiées de Node.js, PHP, nginx,
  MySQL, MariaDB, installations en fil avec leur avancement, serveur de la boîte mail relancé s'il tournait) ; outils
  dans l'île (versions installées, port ou mails non lus) ; page (`shell/devpage.rs` : installées | à installer côte à
  côte, défaut ★, terminaux et projets qui s'en servent, dossier, supprimer en deux clics, filtre et LTS seules pour
  Node.js) ; boîte mail (`shell/mailpage.rs` : marche/arrêt, port, recherche, pages de 50, sélection et lu/non lu/
  supprimer, lecture avec en-têtes sélectionnables, onglets Aperçu/Texte/HTML/En-têtes/Source, HTML dessiné sur
  papier blanc avec images cid/data/web et liens, pièces jointes enregistrées, navigateur, Finder ; lecture du mail et
  du HTML reprises d'egui) ; avis « nouveau mail » qui ouvre le mail ; Claude peut installer Node.js et les
  environnements, proposer les mails et la page Dev. Vu à l'écran le 2026-12-03 : Node.js, PHP, mails (liste, mail
  HTML, en-têtes).
- Nouvelle fenêtre (`shell/tabwindow.rs`) : clic droit d'un onglet › « Déplacer dans une nouvelle fenêtre » (ses
  terminaux continuent, mêmes entités ; fichiers rouverts depuis le disque, git, fichiers et vue BDD refaits là-bas ;
  un fichier modifié non enregistré garde l'onglet ici, avec un message) ; clic droit d'un profil, d'un serveur ou
  d'une base › « Ouvrir dans une nouvelle fenêtre » (son onglet déplacé s'il est ouvert). Vu le 2026-12-03
  (`RONNIE_GPUI_MOVE`) : la commande tapée avant le déplacement est là, le shell répond dans la nouvelle fenêtre.
- Clic droit d'un bouton du dock › « Ouvrir dans une nouvelle fenêtre » (la page, ou les terminaux) ; clic droit du
  bouton fichiers d'un panneau, idem. `code` en monospace dans Nouveautés. Corrigé : chaque fenêtre restaurée au
  lancement se prenait pour la principale (écran de démarrage, visite, questions à chacune) ; vu le 2026-12-03.
- Demande d'attention (`ui/attention.rs`, GPUI n'en a pas) : une commande longue finie ou Claude fini/en attente,
  Ronnie pas devant : le Dock rebondit (macOS), le bouton de la barre des tâches clignote (Windows), la fenêtre
  demande l'attention (X11). Pas vu rebondir. Glisser hors de la fenêtre : init X11/Wayland rebranchée (Linux).
- Bouton Claude dans Teams : le processus `ronnie teams-claude` lancé, tenu au courant (langue, thème) et arrêté par
  l'interface GPUI comme par egui (`app::assist::Assist::tick`, partagé, dans `Shared`) ; la bulle elle-même reste
  dessinée avec egui dans ce processus à part. Extension Outlook synchronisée chaque seconde. Vu le 2026-12-03 : le
  processus démarre avec le réglage et s'arrête avec Ronnie. Pas revu au-dessus de Teams.
- Dictée (`shell/dictation.rs`) : raccourci (appui, ou maintenu le temps de parler), micro dans la barre du panneau où
  Claude tourne (disque rouge qui suit la voix, ce qui est entendu à côté), ordres dits (« nouvelle ligne », « annule »,
  « Échap », « stop micro »), arrêt quand Claude quitte. Pas essayée : sur macOS seule l'appli installée a droit au micro.
- Visite guidée (`shell/tour.rs`) : au premier lancement, après l'écran de démarrage et avant les questions (mémoire
  Claude, sauvegarde), et depuis Paramètres › Général › Démarrage (« Revoir »). Dessin de la nouvelle fenêtre (colonne
  de gauche, en-tête et dock, deux panneaux, musique sous la colonne), textes propres (`tour_glass`, dock et roue dentée
  en haut à droite) ; version 3, donc revue une fois par ceux qui avaient vu celle d'egui. ← → Entrée, Échap passe.
  Vu à l'écran le 2026-12-03 (`RONNIE_GPUI_TOUR=n`) : étapes 1, 3, 6, 9. Pas d'astuces (abandonnées avec l'accueil).
- Projets PHP (dock « php », `shell/projdata.rs` partagé par les fenêtres, `shell/projpage.rs`, `shell/projimports.rs`) :
  projets dans l'île (état, favori, version, menu clic droit), page en cartes (état, adresse, PHP/nginx/base, lancer,
  ouvrir, arrêter, base dans Ronnie, cache, journaux avec point rouge), recherche, tri et groupes, réglages du projet
  choisi (nom, type, PHP, serveur de base, import .sql, groupe, favori, racine, journaux, Xdebug ; relancé s'il tourne),
  nouveau WordPress (versions en ligne), import d'un dossier, dossier des projets choisi, fenêtre des journaux relue
  chaque seconde, nouveau groupe ; « + » de la liste BDD (nouvelle connexion, groupe, .sql, WAMP, Local), import WAMP
  dans l'île BDD, fenêtres Local et .sql, serveur local démarré/arrêté depuis la barre de la vue BDD ; Claude :
  `ronnie projects`, `project new/set/start/stop`, avis qui mène au projet ; projets arrêtés en quittant.
  Vu à l'écran le 2026-12-03 (`RONNIE_GPUI_PAGE=projects`, `RONNIE_GPUI_PROJECTS=logs|wp|group`) : page, cartes,
  réglages, journaux, formulaire WordPress. Pas encore essayé à la main : démarrer un vrai projet, imports, WAMP
  (Windows), Xdebug (Windows), serveur local depuis la vue BDD, menus.
- En-tête : le dock y est passé, à gauche de la recherche (demandé le 2026-12-03, la place du bas rendue) ; la
  recherche y est compacte (loupe, « Rechercher », ⌘ K ; la phrase complète en infobulle et dans la palette).

- Processus (clic sur CPU/RAM de l'en-tête, `shell/procspage.rs`) : charge de la machine, filtre (nom, PID, port,
  commande), les miens / avec un port / lancés dans Ronnie / groupés, tri par colonne, lignes qui ne bougent pas sous
  le pointeur, onglet d'origine (clic : l'onglet), ports (clic : localhost), arrêter en deux clics puis forcer.
  Vu à l'écran le 2026-12-03.

## Inventaire à cocher

### Fenêtre et coquille
- [ ] Fenêtre restaurée (position, taille, écran encore branché — `screens.rs`), plusieurs fenêtres (⌘ N), session restaurée (onglets ouverts et récemment fermés)
- [ ] Écran de démarrage, chargements (`loading.rs`), visite guidée (`tour.rs`) à la 1ʳᵉ ouverture et depuis les paramètres (visite refaite, reste à essayer à la main)
- [ ] Catégories : Local, Fichiers, SSH, BDD, Notes, Musique, Dev, Projets PHP, Suivi — ordre, masquer d'un clic droit, réafficher dans Apparence
- [ ] Barre latérale repliable (⌘ B), rail replié, titre de section collant, défilement
- [ ] Ressources (CPU/GPU/RAM/disques avec historique, détail au survol) → page des processus (`procs.rs`)
- [ ] Cloche et centre des notifications (`bell.rs`), toasts (position réglable), notifications système (`notify.rs`)
- [ ] Carte de mise à jour + installation (`update.rs`)
- [ ] Menu macOS (à propos, réglages, recharger, masquer, quitter, fenêtre) ; raccourci Démarrer Windows
- [ ] Zoom de l'interface (⌘ + / − / 0, molette selon réglage), taille du texte du terminal à part
- [ ] Menu clic droit des champs texte (`textmenu.rs`), contrôle segmenté partout
- [ ] Langues (i18n) : toutes les chaînes reprises telles quelles
- [ ] Palette ⌘ K (nouvelle)

### Onglets, panes, terminal
- [x] Onglets : nouveau (⌘ T), rouvrir (⌘ ⇧ T), fermer, renommer, couleur, dupliquer, nouvelle fenêtre, glisser-déposer, tout fermer, ⌘ 1…9
- [x] Splits droite/bas (⌘ D, ⌘ ⇧ D), redimensionner, déplacer (⌘ flèches), glisser un pane, agrandir (⌘ ⇧ Entrée, double-clic), fermer (⌘ W)
- [ ] Barre du pane : titre, renommer, menu ⚙ / clic droit, « Barre du panneau » (usage Claude, dictée, liens serveurs locaux, Node, GitHub/GitLab, Claude Code, fichiers, commandes, recherche, relance, reconnexion, santé)
- [ ] Rendu : couleurs, gras/italique, souligné, box drawing et Powerline (`boxdraw.rs`), curseur, sélection, copier/coller (règle Ctrl hors macOS), liens cliquables + OSC 8, souris (apps TUI), défilement, touches mortes, IME
- [ ] Intégration shell : OSC 7 (dossier), OSC 133 (marques), historique par terminal, recherche ⌘ F (texte) et ⌘ R (commandes), commandes enregistrées, effacer ⌘ ⇧ K, ⌘ ⌫
- [ ] Complétion de chemins sous le curseur (`complete.rs`), garde « Are you sure, warrior? » (`guard.rs`), « ronnie » tapé (`easter.rs`)
- [ ] Coller/déposer images et fichiers (local ; SSH via `upload.rs`), ⇧ Entrée / ⌥ Entrée dans Claude Code
- [ ] Bouton Claude d'un pane : conversations de tous les comptes, reprise, nouvelle (`history.rs`) ; usage Claude au-dessus des panes (`claude.rs`)
- [ ] Commandes de démarrage, relancer, redémarrer, Node par pane (badge vert, gérer les versions)
- [ ] Pilotage par Claude (`ronnie panes/run/type/keys/tab/profile/note/mails/track/ssh/node/project…`, toasts d'accord) (`drive.rs`)

### Local
- [ ] Profils (sauvegardés = onglets), groupes et sous-groupes, couleurs, barre des profils (`profilebar.rs`), éditeur de profil (dossiers par split, commandes)
- [ ] Espace de travail VS Code (`workspace.rs`) : arbre du dossier de l'onglet, fichier ouvert à droite
- [ ] Catégorie Fichiers (`tree.rs`) : arbre depuis une racine, recherche, nouveau fichier/dossier (clic droit sous les lignes), ouvrir avec (`openwith.rs`)
- [ ] Git (`git.rs`) : changements, diff côte à côte, historique, branches ; tickets (`issues.rs`) et PR/MR (`pulls.rs`) via gh/glab
- [ ] Éditeur (`editor.rs`, `bigtext.rs`) : numéros, couleurs, rechercher/remplacer, aller à la ligne, ⌘ S ; visionneuse gros fichiers (`viewer.rs`) ; images (`imageview.rs`)

### SSH
- [x] Hôtes, groupes, import ~/.ssh/config et PuTTY (.ppk), ajout en ligne de commande, éditeur d'hôte, mots de passe scellés (askpass)
- [x] Reconnexion, santé du serveur (`health.rs`)
- [x] Gestionnaire de fichiers FileZilla (`files.rs`) : deux côtés, transferts, file, renommer/supprimer/nouveau, permissions (`perms.rs`), recherche (`filesearch.rs`), glisser vers le Finder/Explorer (`dragout`)
- [x] Claude Code sur le serveur (`sshclaude.rs`)

### Bases de données
- [x] Connexions MySQL/MariaDB et SQL Server, test, groupes ; bases locales, import WAMP (`wamp.rs`), Local et .sql (`imports.rs`)
- [x] Vue phpMyAdmin (`dbview.rs`) : bases, tables, contenu paginé/trié, structure, édition des cellules, insertion (Valeur/NULL/Défaut)
- [x] Éditeur SQL : coloration, mise en forme, complétion (`sqlcomplete.rs`), historique (`sql.rs`)
- [x] Procédures, fonctions, déclencheurs (`dbview/objects.rs`, `dbview/form.rs`), exports/imports avec progression

### Notes
- [x] Dossiers, notes par date, Markdown éditable et rendu (`notes.rs`), images et pièces jointes, cases à cocher, tableaux
- [x] Afficher/masquer (⌘ ⇧ N), bouton Claude « nettoyer » avec retour arrière, récap de la semaine (`recap.rs`)

### Suivi
- [x] Projets par client, compteurs d'heures, devis et tâches (3 niveaux), temps passés, vue Tâches, vue Projets en cartes (`track.rs`, `trackui.rs`)
- [x] Descriptions Markdown (`mdedit.rs`), calendrier, pièces jointes, export CSV, onglet Claude (`trackchat.rs`)

### Musique
- [x] Radio Subsonic par genre, carte de lecture (`music.rs`), bibliothèque (`library.rs`), touches multimédia et « en cours de lecture »

### Dev
- [x] Node.js (`dev.rs`), PHP et nginx (`envs.rs`), boîte mail de test (`mail.rs`, `mailhtml.rs`), processus et ports
- [x] Projets PHP (`projects.rs`) : cartes, démarrer, cache, logs dans leur fenêtre (`projlogs.rs`), Xdebug (`xdebug.rs`), nouveau WordPress

### Paramètres
- [ ] Général, Apparence, Terminal, Claude (dont récap hebdo, mémoire commune), Musique, Sauvegarde (`backup.rs`), Fichier de config, Journaux, Raccourcis (21 modifiables + fixes, conflits), Fonctions, Nouveautés, À propos
- [ ] Thèmes normaux (ronnie, tokyo-night, catppuccin, dracula, one-dark, nord, gruvbox, solarized, rose-pine, monokai, latte, github-light, solarized-light) traduits en teintes de verre

### En dehors de la fenêtre
- [ ] Bouton Claude dans Teams (`assist/*` : mac, windows, linux) et Outlook (extension, `outlook.rs`) (branchés, à revoir au-dessus de Teams)
- [ ] Dictée (`voice`) (refaite, à essayer dans l'appli installée), simulateur d'activité (refait le 2026-12-03, même raccourci, appliqué chaque seconde ; vu à l'écran) (raccourci caché, jamais dans les menus ni le changelog)

### Thèmes spéciaux, compagnons, pointeurs et traînées — reportés
Compagnons, pointeurs et traînées (`desktop.rs`, `trail.rs`, `drone.rs`, `westeros.rs`, `ronnie desktop-fx`) partent avec eux.
Métal, Jurassic Park, Star Wars, Open space, Gryffondor, Game of Thrones, Lundi matin, Wall Street, Noël
(`hyperspace.rs`, `jurassic.rs`, `office.rs`, `wizard.rs`, `thrones.rs`, `monday_theme.rs`, `wallstreet.rs`, `noel.rs`, `sound.rs`) :
pas refaits à la bascule, à refaire plus tard. Le code egui reste dans l'historique git.

## Réponses
- Page d'accueil (`home.rs`) : abandonnée (2026-12-03), Ronnie s'ouvre sur un terminal vide (au lancement sans onglet,
  et quand le dernier se ferme) ; l'île montre déjà profils, hôtes, bases et onglets. Ses réglages (astuces, hôtes,
  bases sur l'accueil) retirés des paramètres.
- Barre de profils au-dessus des terminaux (`profilebar.rs`) : pas refaite, l'île suffit (2026-12-03) ; le glisser-déposer
  des profils et des groupes passe dans l'île.
- Fichiers SSH : l'onglet SSH bascule du terminal à un FileZilla à deux côtés (ce Mac / serveur), comme egui (2026-12-03) ;
  pas la page serveur de la maquette.
- Quelqu'un qui porte un thème spécial à la bascule repasse au thème par défaut ; son choix est oublié.
- Compagnons, pointeurs et traînées : refaits plus tard, avec les thèmes spéciaux.
- Fond : dessiné par Ronnie (Aurore, Braise, Océan), pas de flou système ni de GPUI patché.
