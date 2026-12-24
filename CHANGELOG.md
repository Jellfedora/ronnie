# Changelog

Les nouveautés de chaque version de Ronnie. La section d'une version sert aussi de notes à sa release GitHub.

## [3.17.0] - 2026-12-24

### Nouveautés

- **Thème Dracula 3D** : dans Paramètres › Apparence, les panneaux en relief d'Obsidienne aux couleurs de Dracula, sur l'aurore violette, turquoise et rose, avec son propre écran de démarrage.
- **Compte Claude au choix** : avec plusieurs comptes Claude Code sur l'ordinateur, tu choisis celui qui répond dans Outlook, dans Teams, pour le récap de la semaine et pour nettoyer une note (Paramètres › Claude ou Extensions). La fenêtre Claude du dock garde son propre choix.

### Améliorations

- **Musique** : l'accueil ne défile plus que de haut en bas, et ses albums tiennent dans la largeur de la fenêtre. Les albums, les artistes et les playlists remplissent toute la largeur, et les boutons d'un album ou d'une playlist sont à côté de sa pochette.

### Corrections

- **Claude dans Outlook, Teams, le récap et les notes** : quand Claude échoue (abonnement terminé, par exemple), son message d'erreur n'est plus pris pour sa réponse.
- **Thème Obsidienne** : un trait noir pouvait apparaître à côté de la pochette d'un album en la faisant pivoter.
- **Terminaux** : fermer un panneau arrête ses programmes au bout d'une seconde, même quand l'ordinateur est très chargé.

## [3.15.0] - 2026-12-23

### Nouveautés

- **Projets PHP en 3D** : avec le thème Obsidienne, les cartes de la page des projets sont des blocs de pierre en relief. Le bloc survolé s'avance, et son arête s'allume selon l'état du projet : vert s'il tourne, ambre au démarrage, rouge en cas d'échec.

### Corrections

- **Lecteur** : avec le thème Obsidienne, on avance ou recule dans la chanson en attrapant le bord lumineux du vinyle et en le faisant tourner. Un clic au milieu met toujours en pause.
- **Lecteur** : la molette au-dessus du vinyle ne change plus le volume ; elle le règle toujours sur le reste de la carte.
- **Lecteur** : glisser la barre de progression ne faisait rien tant que la page Musique n'avait pas été ouverte depuis le lancement.
- **Lecteur** : la barre de progression suit la souris même quand le pointeur s'en écarte en glissant.

## [3.14.0] - 2026-12-22

### Nouveautés

- **Thème Obsidienne, en 3D** : dans Paramètres › Apparence, un thème sombre tout en relief. Les panneaux d'un onglet se rangent en pile, en galerie ou en grille (boutons de l'en-tête, ou palette de commandes), les serveurs sont dans une baie, la chanson en cours tourne sur un vinyle, et Ronnie a son propre écran de démarrage.

### Corrections

- **Lecteur** : le nom de la station se lit en entier, sur la ligne du temps, et les boutons sont mieux répartis.
- **Lecteur** : la barre de progression ne disparaît plus un instant entre deux chansons.

## [3.13.0] - 2026-12-22

### Nouveautés

- **Espace disque** : une page montre ce qui prend le plus de place sur un disque ou dans un dossier, dossier par dossier, ou les plus gros fichiers. Elle s'ouvre en cliquant sur « DISQUE » dans l'en-tête, ou depuis la page Processus. L'analyse se lance à la demande, et son résultat est gardé jusqu'à ce que tu cliques sur « Rafraîchir ».
- **GPU** : la page Processus affiche aussi la charge de la carte graphique.
- **Polices** : dans Paramètres › Apparence, chaque police est montrée telle qu'elle est, et dix nouvelles changent plus franchement de style. Pour l'interface : Space Grotesk, Nunito, Fredoka, Chakra Petch, Bitter et Comic Neue. Pour le terminal et le code : Space Mono, Victor Mono, Courier Prime et VT323.

### Corrections

- **Performance** : la fenêtre se redessinait de plus en plus souvent, jusqu'à la vitesse de l'écran, quand un terminal écrivait beaucoup (Claude au travail, par exemple). Ronnie sollicite moins la carte graphique et le processeur.

## [3.12.0] - 2026-12-21

### Nouveautés

- **Markdown avec rendu** : un fichier `.md` s'ouvre maintenant mis en forme (titres, listes, tableaux, code, cases à cocher), et se modifie directement comme une note. Le bouton `</>` de l'en-tête le remet en texte, l'œil le remet en rendu. Ses liens et ses images à côté de lui s'ouvrent.
- **Paroles** : un bouton sur la carte du lecteur affiche les paroles de la chanson (celles du serveur de musique, sinon celles de LRCLIB). Quand elles sont synchronisées, la ligne chantée est mise en avant et reste visible ; un clic sur une ligne y emmène la chanson.
- **Temps de la chanson** : « 1:20 / 3:40 » sous la barre de progression.
- **Polices** : dans Réglages › Interface, la police de l'interface (Système, Inter, Atkinson Hyperlegible) et celle du terminal et du code (JetBrains Mono, Fira Code, Cascadia Code, IBM Plex Mono, Hack).
- **Certificats SSL des serveurs** : chaque vérification lit les certificats de nginx, d'Apache et de Let's Encrypt. La carte montre celui qui expire en premier, et une pastille prévient 3 semaines avant (rouge la dernière semaine, ou une fois expiré) ; le serveur passe alors dans « À surveiller ».
- **Playlists sans doublons** : un titre déjà dans une playlist n'y est plus ajouté une deuxième fois, et un bouton « Retirer les doublons » nettoie celles qui en ont.
- **Nouvel onglet** : les raccourcis se réordonnent en les glissant, et leur nom se propose tout seul pendant qu'on tape l'adresse.

### Corrections

- **Page Serveurs** : les cartes remplissent toute la largeur, avec autant de colonnes que l'écran le permet.
- **Lecteur** : la barre de progression ne reste plus bloquée quand on la lâche en dehors (elle revenait au même endroit à chaque chanson).
- **Lecteur** : une pochette qui n'a pas pu se charger (réseau pas encore revenu après la veille) est redemandée au bout de quelques secondes.
- **Terminal** : les colonnes de `ls` s'alignent de nouveau (les tabulations étaient mal dessinées).
- **Performance** : un terminal qui écrit beaucoup ne redessine plus la fenêtre plus de 30 fois par seconde, et une notification derrière une autre application ne la redessine plus en continu.
- **Sécurité** : la signature de la mise à jour Linux (AppImage) est vérifiée avant l'installation.

## [3.11.0] - 2026-12-17

### Nouveautés

- **Akuiteo aux couleurs de Ronnie** : l'extension habille aussi Akuiteo (CRM, agenda, notes de frais…) avec ton thème et ton fond, en sombre comme en clair, et le modernise : menu latéral en carte, icônes fines, champs et boutons arrondis, tableaux allégés.

### Corrections

- **Outlook web aux couleurs de Ronnie** : les mails de la liste redeviennent lisibles (leur fond prenait la couleur du texte), et le fond de la page et l'en-tête suivent maintenant ton thème.
- **Nouvel onglet réorganisé** : les raccourcis en rangée d'icônes sous la recherche, la météo en bandeau, et les flux RSS côte à côte, de même hauteur, sans trou entre les blocs. Chacun (heure, recherche, raccourcis, météo, flux) s'affiche ou s'enlève avec un interrupteur en haut des réglages (la roue). Un onglet laissé ouvert se met à jour tout seul : articles, météo et « il y a 2 h ».
- **Thème de Chrome** : l'onglet actif se voit, où qu'il soit dans la barre (il se confondait avec le fond hors des taches de couleur).
- **Thème de Chrome** : changer seulement le fond dans Ronnie est maintenant pris par Chrome à son prochain lancement.
- **Curseur de la souris** : une flèche sur la barre de défilement horizontale et les numéros de ligne de l'éditeur (c'était le curseur de texte), et sur les images des notes. Pendant qu'on glisse un séparateur ou une barre, le curseur ne change plus en route.

## [3.10.0] - 2026-12-16

### Nouveautés

- **Nouvel onglet Ronnie dans Chrome et Edge** : l'extension de Ronnie remplace la page du nouvel onglet par une page à ses couleurs (toujours ton thème et ton fond) : l'heure, une recherche, la météo, tes flux RSS et tes raccourcis. Tout se règle sur la page avec la roue en haut à droite, et Ronnie garde une copie de tes réglages dans sa sauvegarde journalière (export et import en fichier aussi).
- **Chrome aux couleurs de Ronnie** : un thème pour le navigateur (onglets, barre d'adresse, fond derrière les onglets), et Outlook web prend aussi les couleurs de ton thème.
- **Paramètres › Extensions** : tout ce qui touche à l'extension au même endroit, avec « Installer dans Chrome » (ou Edge) qui ouvre la page des extensions et te montre le dossier à y glisser. L'extension porte maintenant l'icône de Ronnie.
- **Toc toc (MacBook)** : enregistre ta propre séquence de tapes sur le Mac ; la rejouer met Ronnie au premier plan, et l'ouvre s'il était fermé. Tolérance et sensibilité réglables, dans Paramètres › Général. Coupé par défaut : macOS demande ton mot de passe une fois pour installer le petit service qui lit l'accéléromètre.

## [3.9.0] - 2026-12-16

### Nouveautés

- **L'île s'élargit** : glisse son bord droit pour la rendre plus large ou plus étroite (de 240 à 560 px). Ronnie s'en souvient, et un double clic sur le bord lui rend sa largeur d'origine.
- **La musique ne s'arrête plus** : à la fin d'un album ou d'une playlist, la lecture enchaîne sur des morceaux dans la même veine (les titres similaires du serveur, sinon le même genre). La page Musique affiche alors « Dans la veine de… ».
- **Projets : groupes repliables** : un clic sur le titre d'un groupe replie ses projets, sur la page comme dans la colonne de gauche, et Ronnie s'en souvient. Merci Jonathan !
- **Bulles d'aide dans les panes** : la version de Node.js, les liens des serveurs locaux, les commandes, les options du panneau et les flèches de la recherche ont maintenant une bulle au survol.

### Corrections

- **Notifications** : un clic en dehors du panneau le ferme. Les clics et la molette sur le panneau ne passent plus au pane ou au profil en dessous (« Tout effacer » n'envoie plus ailleurs).
- **Claude du dock** : la conversation ne redescend plus toute seule pendant que Claude répond si tu es remonté pour lire.
- **Panes empilés** : un pane garde toujours sa barre entière visible, le séparateur s'arrête avant.
- **Page d'accueil des serveurs** : le bouton de l'île ouvre à nouveau la liste des serveurs par-dessus.
- **Champs de texte** : un texte trop long, hors édition, commence par « … » au lieu d'une lettre coupée en deux.
- **Éditeur de serveur SSH** : une clé à part montre le nom de son fichier dans le menu au lieu de « Autre fichier… ».

## [3.8.0] - 2026-12-11

### Nouveautés

- **Nouvelle icône** : la tuile rose avec le R noir, choisie au vote. Elle reste lisible en tout petit, dans la barre des tâches comme dans le dock. Merci Jonathan !
- **Claude pilote le navigateur** : le bouton Claude d'un pane local lance Claude Code avec `--chrome`, pour qu'il puisse se servir de Chrome (extension Claude in Chrome).

### Corrections

- **Page d'accueil des serveurs** : le texte des chiffres du haut ne dépasse plus de sa carte.

## [3.7.0] - 2026-12-09

### Nouveautés

- **Serveurs** : SSH et BDD ne font plus qu'une section, « Serveurs ». Elle a deux onglets, Terminaux et BDD, et les bases sont rangées sous leur serveur. Les bases de cet ordinateur passent dans Local, dans un onglet BDD à côté de Terminaux, Fichiers et Git.
- **Page d'accueil des serveurs** : un clic sur « Serveurs » montre tous tes serveurs d'un coup d'œil.
  - Chaque carte montre le logo du système, sa version, s'il est à jour ou encore maintenu, les correctifs de sécurité, un redémarrage demandé, les services en échec et les conteneurs Docker.
  - Elle a aussi des jauges CPU, RAM et disque, tous les disques, la durée depuis le démarrage, l'IP, le noyau et le processeur.
  - Les chiffres du haut servent de filtres, et un champ de recherche trouve un serveur. Les groupes se replient.
  - Rien ne se connecte tout seul : « Vérifier » (ou « Tout vérifier ») se connecte le temps de lire les infos, puis se déconnecte. Ronnie garde les dernières infos connues.
- **Bases sur les serveurs** : Ronnie repère MySQL / MariaDB sur un serveur vérifié et propose de l'ouvrir via SSH. « + Ajouter un accès » crée une autre connexion sur le même serveur, avec un autre utilisateur ou une autre base.
- **Système des serveurs SSH** : dans la barre du pane, une étiquette montre le système et sa version (Debian 12.8…), s'il est à jour, les correctifs de sécurité en attente et la fin de support (Debian 11 : plus maintenue). Un clic vérifie à nouveau.
- **Redémarrer un serveur** depuis la barre du pane SSH, après confirmation.
- **Partager des serveurs SSH** : l'icône de partage en haut de la section crée un fichier `.ronnie-ssh` à envoyer, sans mot de passe ni clé. On peut cocher un groupe entier. Ton collègue l'importe par + › « Importer des serveurs partagés… ».
- **Historique des notifications** : les 500 dernières sont gardées. « Voir les notifications » sous la cloche ouvre une page avec recherche et filtres. Les notifications ne s'effacent plus quand on les a vues ; une croix les supprime une par une, et « Tout effacer » les supprime toutes. Celles d'une commande terminée disent de quel profil ou serveur elles viennent.
- **Musique : playlists et statistiques** : on crée, renomme et supprime des playlists, on y ajoute des morceaux (même depuis une autre playlist), on les réordonne. Les statistiques du serveur montrent les morceaux, albums et artistes les plus écoutés, sur tous tes appareils.
- **Compte Claude** : une étiquette « Perso » ou « Pro » dans la barre du pane montre avec quel compte Claude Code tourne.
- **Claude pilote davantage Ronnie** : `ronnie db` et `ronnie db open` ouvrent une connexion (sur une base ou une table) ; `ronnie settings`, `ronnie set` et `ronnie themes` changent les réglages, le thème et le fond d'écran.

### Corrections

- **Mot de passe sudo** : Ronnie propose à nouveau de saisir le mot de passe enregistré (⌘ ↩).
- **Modifier un serveur** est revenu dans le menu de l'onglet et du pane SSH.
- **Éditeur de serveur** : la méthode de connexion et la clé se choisissent dans une liste déroulante.
- **Recherche de fichiers** : une croix vide le champ.
- **« Ouvrir un serveur »** : le bouton ne déborde plus.
- **La catégorie** n'est plus allumée quand on est sur Musique, Notes ou Suivi.

## [3.6.1] - 2026-12-08

### Nouveautés

- **Surveiller un fichier** : clic droit sur un fichier › « Surveiller (tail -f) » l'ouvre à sa fin, et ce qui s'y ajoute s'affiche en direct (en SSH comme sur cet ordinateur).
- **Actualiser un fichier ouvert** : un bouton dans l'en-tête de l'éditeur relit le fichier et revient sur la ligne du curseur. Il est grisé tant que des modifications ne sont pas enregistrées.
- **Plusieurs fenêtres sur un même serveur ou profil** : « Ouvrir dans une nouvelle fenêtre » ouvre une session à part, même quand le serveur, le profil ou la base est déjà ouvert. Pour déplacer un onglet, c'est « Déplacer dans une nouvelle fenêtre » dans son menu.
- **La mise à jour** s'affiche dans un bloc à part sous l'île, comme le lecteur de musique.

### Corrections

- **Défiler en largeur dans un fichier** : une barre de défilement horizontale apparaît sous les lignes trop longues (on la glisse, ou on clique pour sauter), et Maj + molette défile en largeur, dans l'éditeur comme dans le lecteur des gros fichiers.
- **Panes relancés** : l'invite ne se mélange plus au contenu restauré (morceaux du nom d'utilisateur répétés). Les débris déjà sauvegardés disparaissent au prochain relancement.
- **Texte dupliqué en SSH** quand on divise ou déplace des panes : le programme ne reçoit la nouvelle taille qu'une fois le geste fini.
- **Les menus** s'élargissent selon leur texte : « Déplacer dans une nouvelle fenêtre » n'est plus coupé.
- **Les panes SSH** ne se renomment plus : ils gardent le nom du serveur.

## [3.6.0] - 2026-12-08

### Nouveautés

- **Copier-coller dans le gestionnaire de fichiers** (SSH et local) : ⌘ C, ⌘ X et ⌘ V (Ctrl sous Windows et Linux), et « Copier », « Couper », « Coller » dans le menu clic droit. Collé dans le même dossier, l'élément est renommé tout seul (« nom copie », « nom copie 2 »…). Collé sur un nom qui existe déjà, le dialogue propose « Garder les deux », qui renomme la copie. Coller d'un côté à l'autre envoie ou télécharge.
- **Sélection au clavier dans le gestionnaire de fichiers** : les flèches déplacent la sélection, Maj + flèches l'étendent, Début / Fin et Page précédente / suivante sautent, la ligne reste visible. Maj + clic sélectionne une plage et ⌘ / Ctrl + clic ajoute à la sélection.
- **Linux** : plus de barre de titre du système. Ronnie dessine ses propres boutons de fenêtre comme sous Windows, avec un fin bord de verre autour de la fenêtre ; l'en-tête et le fond déplacent la fenêtre, ses bords la redimensionnent.

### Corrections

- **Déplacer la fenêtre** : sous macOS et Windows, l'espace libre de l'en-tête, le nom de l'île et le fond entre les blocs déplacent à nouveau la fenêtre. Sous macOS, un double clic fait ce que disent les réglages du système.
- **Les champs de texte** défilent quand le texte est trop long : un long chemin dans « Copier vers… » ne dépasse plus du champ.

## [3.5.1] - 2026-12-07

### Corrections

- **Le thème de Noël** se choisit à nouveau dans Réglages › Apparence › « De saison » : sa carte n'était plus qu'une fine ligne.

## [3.5.0] - 2026-12-07

### Nouveautés

- **Le thème de Noël**, dans une nouvelle section « De saison » de l'Apparence. Il se met tout seul du 1er décembre au 6 janvier, un message le dit, et ton thème d'avant revient après les fêtes. On y voit une nuit d'hiver avec des étoiles, un croissant de lune, des collines enneigées et des sapins. La neige tombe derrière le verre, une guirlande lumineuse court en haut de la fenêtre et le traîneau du Père Noël passe dans le ciel. Chaque terminal a sa scène d'hiver derrière le texte : sapin décoré, cadeaux, bonhomme de neige. La neige se dépose sur le verre, des stalactites pendent sous les capsules de l'en-tête et le givre gagne les coins. Un réglage coupe les animations pour ne garder que les couleurs et la nuit.
- **Le thème Stranger Things** va plus loin :
  - dans chaque terminal, derrière le texte, le mur de lettres de l'alphabet, avec une ampoule au-dessus de chaque lettre. De temps en temps, les ampoules épellent un mot ;
  - des racines courent sur le haut des panneaux, la végétation gagne les coins, et le bord du verre est éclairé de rouge ;
  - les ampoules colorées pendent sous les capsules de l'en-tête.

### Corrections

- **Linux (X11)** : Ronnie se lance à nouveau, il plantait au démarrage. Sous X11, glisser des fichiers vers le gestionnaire de fichiers, le signal d'attention de la fenêtre et le bouton Claude sur Teams sont coupés pour l'instant.
- **Le thème Stranger Things** est moins fatigant : la fenêtre ne tremble plus quand la créature sort, et les lumières s'éteignent en fondu au lieu de clignoter.
- **Renommer un profil, un onglet ou un groupe** : un clic dans le champ ne fait plus perdre la main au clavier (Entrée et Échap ne répondaient plus). Un clic ailleurs termine le renommage.
- **La consommation de Claude** dans la barre des panes garde la même largeur, quels que soient les chiffres.
- **Le logo GitHub** dans la barre des panes a la même taille que les autres icônes.

## [3.4.0] - 2026-12-07

### Nouveautés

- **Le thème Stranger Things**, dans une nouvelle section « Univers » de l'Apparence : une petite ville la nuit sous un ciel rouge, avec des éclairs, du brouillard, des cendres, le phare d'un vélo qui perce la brume et une enseigne RONNIE en néon. De temps en temps, ou quand tu tapes vite, une créature de racines sort d'une faille rouge : les lumières s'éteignent et la fenêtre tremble. Des ampoules colorées courent le long du haut, des racines gagnent les coins des panneaux quand tu ne tapes rien, et un voile rouge tombe quand le processeur est chargé.
- **Le Suivi** :
  - on note qui a demandé le temps passé (formulaire, colonne, CSV, recherche, `ronnie track task --by`) ;
  - « Saisi par » et « Traité par » disparaissent ;
  - modifier ou supprimer une entrée se fait avec de vrais boutons à icône.

### Corrections

- **La sélection dans le terminal** se voit bien sur le fond en verre.
- **La fenêtre de Claude agrandie** a le même verre que les pages, au lieu d'être presque opaque.
- **Les jauges de ressources** ont une largeur fixe : l'en-tête ne bouge plus quand les chiffres changent.
- **Le Suivi** : le texte d'une charge sur une couleur claire (le jaune pâle de la maintenance) est foncé, donc lisible.

## [3.3.1] - 2026-12-04

### Nouveautés

- **La musique sur une enceinte ou une TV** : un bouton de la carte du lecteur liste les appareils Google Cast du réseau (Google Home, Chromecast, TV). La musique part dessus, et pause, saut, avance et volume suivent. Au premier essai sur Mac, autorise Ronnie à accéder au réseau local.
- **Claude dans le dock** :
  - un **+** pour lui joindre des documents ou des images, et **⌘ V** pour lui coller une capture ;
  - les pièces jointes s'affichent dans la conversation (les images en vignette), et un clic les ouvre ;
  - un clic sur une commande qu'il a lancée la déplie, avec ce qu'elle a répondu ;
  - un bouton l'agrandit à toute la place à côté de l'île, et un autre efface le message en cours.
- **Claude pilote Ronnie** : quand tu lui demandes de t'emmener quelque part (un profil, la musique, le suivi, les paramètres…), il le fait directement, sans notification à accepter.
- **Les ressources en couleur** : CPU, RAM et disque passent au jaune, à l'orange puis au rouge en approchant de la limite. Le GPU s'affiche aussi, et le survol ouvre le détail : la dernière minute en courbe, la mémoire et chaque disque.
- **Windows** : les boutons de la fenêtre (réduire, agrandir, fermer) sont dans l'en-tête, et la fenêtre se déplace en la saisissant par l'en-tête ou le fond.

### Corrections

- **La molette** ne fait plus défiler le terminal sous une fenêtre ouverte par-dessus (Claude, profils, dialogues…).
- **Reprendre des profils** dans le Suivi propose de nouveau tous les profils, et pas seulement ceux créés récemment.
- **L'île** ne garde plus « Local » sélectionné sur les pages Musique, Suivi, etc.
- **Windows** : Ronnie ne plante plus quand un projet ouvre son site dans le navigateur.

## [3.2.0] - 2026-12-04

### Nouveautés

- **L'île allégée** : elle ne montre plus que les terminaux et les connexions SSH ouverts. L'icône liste, à droite du titre, ouvre tes serveurs ou tes profils enregistrés (par groupe, avec clic droit et glisser-déposer) ; le **+** ajoute un serveur, un groupe ou importe `~/.ssh/config` côté SSH, ouvre un terminal côté Local.
- **L'en-tête se réorganise** : le bouton Claude, le dock, la recherche et le bloc ressources, notifications et paramètres se déplacent par glisser-déposer, et l'ordre est gardé.
- **La musique dans ⌘ K** : avec un serveur de musique, la palette trouve aussi les artistes, albums et chansons. Un artiste ou un album s'ouvre dans la page Musique, une chanson se lance.
- **La file de lecture** : un bouton sur la carte du lecteur montre la chanson en cours et celles à suivre ; un clic en lance une, la croix la retire.
- **La musique reprend où elle en était** : en rouvrant Ronnie, le lecteur revient sur la même file, la même chanson et au même endroit, en pause.
- **Un loader pendant la connexion SSH** : le nom et l'adresse du serveur, et le temps d'attente s'il tarde.
- **Claude dans le dock** : le champ s'agrandit avec la question (⇧ Entrée ou ⌥ Entrée pour aller à la ligne), et ses réponses évitent les tableaux, trop larges pour la fenêtre.

### Corrections

- **Redimensionner les panneaux** remarche : la séparation montrait la double flèche mais ne bougeait pas.
- **Le clic droit dans un terminal** ouvre de nouveau le menu du panneau (copier, coller, diviser…).
- **Les notifications** s'alignent sur la page au lieu d'être décalées vers la gauche.
- **Trois réglages remarchent** : le presse-papiers depuis les programmes (vim, tmux, y compris en SSH), la taille du texte à la molette avec la touche choisie, et sous Windows la relance d'un PowerShell resté muet au démarrage.
- **Claude dans le dock** : une longue question revient à la ligne dans sa bulle au lieu de déborder.

## [3.1.0] - 2026-12-04

### Nouveautés

- **Claude dans le dock** : un bouton à gauche du dock ouvre une fenêtre où demander n'importe quoi à Claude, une question comme une action sur l'ordinateur. Il répond au fil de l'eau, montre ce qu'il fait, et garde l'historique des conversations. Le compte Claude se choisit en haut de la fenêtre (claude, claude-pro…). Claude Code doit être installé.
- **Claude aux commandes de la musique** : « fais-moi une file de chansons Disney », et Claude cherche sur le serveur de musique, choisit et lance la lecture dans Ronnie. Il peut aussi mettre en pause, passer au suivant, régler le volume, lancer un album ou une radio, et créer ou modifier des playlists quand on le lui demande. Depuis le bouton du dock comme depuis Claude Code dans un terminal.

### Corrections

- **Windows** : Ronnie 3.0.0 se fermait dès son lancement ; il s'ouvre de nouveau.
- **Le bouton Claude au-dessus de Teams** est de retour : il ne s'affichait plus depuis la 3.0.0, et sa fenêtre ne montrait qu'un coin.
- **Teams** : avec un message vide, Claude ne reformule plus le texte d'aide « Taper un message ».

## [3.0.0] - 2026-12-04

### Nouveautés

- **Ronnie fait peau neuve** : toute l'interface est refaite, en verre, plus fluide, sur macOS, Windows et Linux. Rien n'est perdu, mais beaucoup a changé de place : une visite guidée en 10 étapes t'y retrouve au premier lancement.
- **L'île** remplace la barre latérale : Local, SSH et BDD en segments, avec les onglets de chaque côté en cartes. Le bouton Fichiers et Git y sont aussi.
- **L'en-tête** : le dossier et le titre de ce qui est affiché, le dock (terminaux, Dev, Notes, Suivi, Musique, projets PHP), la recherche, les ressources de la machine (processeur, mémoire, disque, chacun au survol), la cloche et les paramètres.
- **Palette ⌘ K** (Ctrl+Shift+K sous Windows et Linux) : un onglet, un serveur, une base, une action ou un réglage, au clavier. Effacer le terminal passe à **⌘ ⇧ K**.
- **Écran de démarrage** refait : le verre qui se forme, puis se brise.
- **Fonds** Violet, Braise et Océan derrière le verre (Paramètres › Apparence).
- **Glisser un panneau** par sa barre pour l'échanger avec un autre ou le poser à côté.
- **Un double-clic sur le fond** de la fenêtre lui fait remplir l'écran.

### Changements

- **⌘ + / ⌘ − / ⌘ 0** changent la taille du texte des terminaux (comme ⌘ ⌥ + / − / 0) : il n'y a plus de zoom de toute l'interface.
- **Les boutons de la fenêtre** (fermer, réduire, plein écran) sont dessinés par Ronnie sous macOS, plus faciles à toucher.
- **Le bouton Claude au-dessus de Teams** est refait avec la nouvelle interface.

### Retraits

- **Les effets sur tout l'écran** (compagnons hors de Ronnie) s'en vont.
- **Les thèmes spéciaux** reviendront plus tard ; un thème spécial choisi repasse au thème par défaut.
- **La barre des profils et ses flèches** : les profils sont dans l'île.

## [2.2.1] - 2026-12-01

### Corrections

- **Le bouton Claude d'un pane montre les conversations de tous tes comptes Claude** : celles d'un second compte (lancé avec `CLAUDE_CONFIG_DIR`, comme `~/.claude-pro`) n'apparaissaient pas. Elles portent maintenant le nom de leur compte, reprennent sur ce compte, et chaque compte a sa « Nouvelle conversation ».

## [2.2.0] - 2026-12-01

### Nouveautés

- **`ronnie help`** : toutes les commandes de Ronnie en ligne de commande, avec leurs options (comme `ronnie --help`). Claude Code, lancé dans un pane, sait qu'il peut la lire avant de deviner une commande.
- **Claude agit vraiment dans un pane** : `ronnie keys <pane> ctrl-c` (aussi Échap, Entrée, les flèches, Tab, une lettre…) arrête ce qui tourne, répond à une question ou quitte un pager, et `ronnie type <pane> --no-enter` tape sans valider. Claude peut ainsi redémarrer lui-même un serveur de dev au lieu de te le demander.
- **Agrandir un panneau** : un double-clic sur la barre d'un panneau, son nouveau bouton à flèches ou ⌘ ⇧ Entrée (Ctrl+Shift+Entrée sous Windows et Linux) lui donne toute la place de l'onglet ; le même geste ramène les panneaux partagés. Ajouter ou fermer un panneau, ou passer à un autre, revient aussi au partage. Le bouton se masque dans Barre du panneau, et le raccourci se change dans Paramètres › Raccourcis.

### Changements

- **Renommer un panneau** passe par son menu (clic droit ou ⚙ › Renommer le panneau) quand l'onglet en a plusieurs : le double-clic sur la barre les agrandit désormais.

### Corrections

- **Les boutons d'un panneau étroit restent chez lui** : quand on réduit trop la largeur d'un panneau, les icônes de sa barre ne débordent plus sur le panneau voisin ; elles s'arrêtent à son bord.

## [2.1.0] - 2026-11-30

### Nouveautés

- **Vider le cache d'un projet PHP** (par Jonathan) : un bouton balai sur la carte des projets PrestaShop et WordPress, aussi dans leur menu au clic droit, vide leur cache sur ton ordinateur (`var/cache` de PrestaShop, ou ceux de Smarty et l'index des classes en 1.6 ; `wp-content/cache` des extensions de cache de WordPress). Le site le reconstruit à la page suivante.

### Retraits

- **Plus de Mathéo** : la plante verte, ses conseils, son arrosoir et sa place sur le Dock s'en vont, avec leurs réglages dans Paramètres › Apparence.

### Corrections

- **L'usage de Claude au-dessus des panes suit le bon compte** : avec plusieurs comptes Claude Code (un autre dossier par `CLAUDE_CONFIG_DIR`), chacun garde son propre usage, et chaque pane affiche celui du compte qui y tourne, au lieu du dernier à avoir répondu.

## [2.0.0] - 2026-11-27

### Retraits

- **Plus de statistiques d'usage** : Ronnie n'envoie plus rien à floor (compteurs, lancements, plantages), et l'interrupteur de Paramètres › Général s'en va. Le fichier qui les gardait est effacé au lancement. Demande floor 0.34.0.
- **Plus de synchronisation des notes** : les notes restent sur l'ordinateur, sans copie sur le serveur, et l'interrupteur de Paramètres › Compte s'en va. Demande floor 0.34.0.
- **Plus de compte** : ni connexion, ni pseudo, ni avatar, et l'onglet Paramètres › Compte s'en va. Ronnie ne parle plus au serveur que pour ses mises à jour. Demande floor 0.34.0.

### Changements

- **Le Suivi de projets est sur l'ordinateur** : projets, compteurs d'heures, devis, tâches prévues, temps passés et fichiers joints sont gardés dans le dossier de Ronnie, plus sur le serveur. Plus de partage avec des collègues ni d'onglet Accès, et plus besoin de compte pour s'en servir. Les projets d'avant, restés sur le serveur, ne sont pas repris.
- **La sauvegarde prend tout ce qui reste sur l'ordinateur** : en plus des réglages, des historiques et des notes, le Suivi (et ses fichiers), ses conversations avec Claude, les conversations Claude rapatriées des serveurs SSH et l'état de Mathéo.

## [1.12.0] - 2026-11-27

### Retraits

- **Plus de jeux** : Speed Metal, Puissance 4, Larsen, Ronnie.io, Lundi matin, Ronnie Run, Riff Hero, Backstage, Bug Hunt, le Démineur, Pause Café, Ronnie Corp, la Pêche aux talents et Open Space s'en vont, avec la catégorie Jeux, leurs classements et la limite des heures de travail. Le récap de la semaine ne compte plus le temps de jeu. Demande floor 0.31.0.
- **Plus de tchat**, ni sa catégorie : les messages, groupes, fichiers, GIF et émojis, le wizz, le cochon, Hodor, la morsure et le chèque géant. Les cadres d'avatar, les titres et les badges partent avec lui. Demande floor 0.31.0.
- **Plus d'onglet Récompenses** dans les paramètres.
- **Plus de catégorie Téléchargements** : Ronnie ne propose plus d'installer Serj ni Till (ceux déjà installés restent dans son dossier). Demande floor 0.31.0.

### Nouveautés

- **Tout ce qui se gagnait est à tout le monde** : les thèmes (Ronnie Métal, Jurassic Park, Star Wars, Open space, Gryffondor, Game of Thrones, Lundi matin, Wall Street, Noël), les pointeurs, les deux traînées, le mouton à cinq pattes et tous les compagnons (la horde de 10 h, Gérard, Mathéo, le droïde, l'elfe, la licorne, le louveteau, le traîneau, la neige, le drone) se choisissent dans Paramètres › Apparence. Les boutons Claude des notes marchent sans condition.

### Corrections

- **Windows, Ronnie s'appelle « Ronnie » dans la recherche** : Ronnie se met dans le menu Démarrer à son lancement, avec un R majuscule (la recherche ne trouvait que le fichier « ronnie.exe »), et suit l'exe s'il est déplacé.

## [1.11.0] - 2026-11-24

### Nouveautés

- **Open Space, un nouveau jeu au long cours** : construis ton open space en 2,5D, du bureau du boss (niveau 1 à 10) aux machines à café et aux serveurs de prod qui produisent café et budget, même Ronnie fermé ; recrute 9 sortes de troupes (stagiaire, dev, testeur, DevOps, commercial…), le lead dev en héros, et pars en raid contre 50 entreprises rivales en 5 chapitres, avec des cartes de combat (Hotfix, Daily stand-up, Déploiement du vendredi…) et 44 missions pour guider les débuts. À gagner : le drone de livraison qui longe le bas de l'écran (50 étoiles de campagne) et le cadre d'avatar « Pare-feu » (bureau du boss au niveau 10). Demande floor 0.30.0. Merci Jonathan.
- **Un thème de Noël** : vert sapin, blanc neige, rouge et or ; des guirlandes qui clignotent, du houx, un village enneigé au pied de la barre latérale où passe le traîneau du Père Noël, un sucre d'orge en pointeur qui sème des flocons. Mis pour tout le monde à la première ouverture de chaque saison (du 1er décembre au 6 janvier), avec un cadeau qui s'ouvre sur « Jingle Bells » ; on l'enlève quand on veut, et il reste dans les récompenses une fois eu. Hors de la fenêtre, chacun avec son interrupteur : le traîneau au bas de l'écran, une averse de neige de temps en temps. Merci Jonathan.
- **Lundi matin, l'arme à la molette** : sur le terrain, la molette passe à l'arme suivante ou précédente (un cran, un changement ; un geste sur une Magic Mouse ou un pavé, un seul changement). Les touches 1 à 8 marchent toujours. Merci Jonathan.
- **Lundi matin, la note de service au clic droit**, E toujours là. Merci Jonathan.
- **Lundi matin, la plante verte, le tampon et le scotch comptent pour l'arsenal** : 100 soins de 10 PV pour la plante, 100 zombies tamponnés ou scotchés pour les deux autres ; la bulle du succès dit où en est chaque arme (« Tampon : 42/100 tamponnés »). Demande floor 0.30.0. Merci Jonathan.

## [1.10.0] - 2026-11-20

### Nouveautés

- **Une nouvelle page des jeux, rangés par genre** : À plusieurs (Puissance 4, Larsen, Ronnie.io, Lundi matin), Arcade (Speed Metal, Ronnie Run, Riff Hero, Backstage, Bug Hunt), Réflexion (Démineur, Pause Café), Gestion et collection (Ronnie Corp, Pêche aux talents). Chaque carte a une bannière aux couleurs de son jeu, avec ses récompenses ; survolée, elle se soulève et son icône flotte. Un jeu assez joué pour la demi-journée a sa bannière assombrie, et la note dit quand il revient. Merci Jonathan.

### Retraits

- **Le Président s'en va**, le jeu et ses tables en ligne. Demande floor 0.29.0. Merci Jonathan.

## [1.9.0] - 2026-11-19

### Nouveautés

- **Ronnie Corp a une fin** : à l'étape « Empire mondial », la partie s'arrête et la boîte ne bouge plus (les chiffres ne s'emballent plus). Une notification le dit où que tu sois dans Ronnie, et un générique de fin raconte la suite : tu as tout revendu et ouvert une boulangerie. Rien ne repart tout seul : « Nouvelle partie » recommence au garage, étoiles, talents et vie privée compris, en gardant les records et les récompenses. « Plus tard » laisse la partie finie, à relancer depuis le Bureau.
- **Lundi matin, le succès « 100 zombies avec chaque arme »** : en passant sur lui dans la Carrière, la liste des 8 armes dit lesquelles sont validées (✓) et où en sont les autres (42/100…).
- **Lundi matin, la tourelle sur soi** : achetée à la machine à café, elle ne se pose plus toute seule. Tu la gardes sur toi (3 au plus) et tu la poses quand tu veux, où tu vises : F enfoncé montre où elle ira et jusqu'où elle tirera, F relâché la pose. Demande floor 0.28.0.
- **Lundi matin, ton perso se repère mieux** : un anneau à ta couleur au sol sous toi, une flèche au-dessus de ta tête et ton pseudo sur fond sombre ; les pseudos des autres prennent leur couleur.
- **Lundi matin, des vagues moins chargées après la 15** : 2 zombies de plus par vague au lieu de 4, un quart de moins dans les vagues à objectif (les trois baies de la 18…), et ils arrivent moins vite. Demande floor 0.28.0.

## [1.8.0] - 2026-11-19

### Nouveautés

- **Suivi, la vue « Tâches »** : à côté des projets, toutes les tâches de tous les projets dans un seul tableau, par client puis projet : demandeur, qui l’a traitée (ceux qui ont saisi du temps dessus), dates de demande, de fin prévue et de fin réelle, environnement, temps estimé et passé, avancement, statut, et les totaux par projet. Un clic sur la ligne d’un projet replie ou déplie ses tâches. Filtres par client, projet et statut, recherche, « En cours » ou « Archives », et des filtres dans les en-têtes (demandeur, traité par, environnement). Le statut se change d’un clic sur sa pastille, une tâche en retard ressort en rouge, un clic sur une tâche l’ouvre.
- **Suivi, des tâches plus complètes** : six statuts (à faire, en attente, en cours, terminé, en production, annulé), chacun sa couleur ; les dates (demande, fin prévue, fin réelle, mise en production, remplies d’elles-mêmes en passant « terminé » ou « en production »), le demandeur, l’avancement (calculé depuis le temps passé, ou donné), un commentaire, et où en est la tâche : local, dev, test ou prod (prod d’elle-même en passant « en production »). Demande floor 0.27.0.
- **Suivi, de vrais tableaux** : les tâches d’un devis et celles hors devis, le temps passé (par jour, avec son total) et les saisies d’un compteur s’affichent en tableaux, les mêmes partout : en-têtes, lignes et colonnes séparées, chiffres alignés à droite.
- **Suivi, la page « Projets »** : une grille de cartes sur toute la largeur, chacune avec son client, son équipe, le temps du mois et en tout, son compteur, ses tâches en cours, à faire, en attente et en retard, sa prochaine échéance et sa dernière modification.
- **Ronnie Corp** : la priorité du ou de la chef·fe de projet, dans Direction › Automatisations : les contrats d’abord, équilibré (la moitié de l’équipe sur les produits) ou les produits d’abord. Merci Jonathan.

## [1.7.0] - 2026-11-19

### Nouveautés

- **Suivi, des documents joints** : un PDF, un Word, un Excel, une image… se joint au projet (le contrat, une carte « Documents » sur sa vue d’ensemble), à un compteur, à un devis, à une tâche prévue ou à un temps passé : bouton « Joindre un fichier… » ou fichiers glissés sur la fenêtre, 25 Mo au plus. Gardés par floor, partagés avec l’équipe du projet ; un clic les ouvre, leur auteur ou un gestionnaire les retire. Demande floor 0.26.0.
- **Suivi, une image collée dans une description** : ⌘ V avec une capture d’écran dans la description d’un temps, d’un devis, d’une tâche prévue ou la note du projet la met dans le texte, où elle s’affiche.

### Corrections

- Mathéo retombe sur l’écran qui est sous lui quand deux écrans sont l’un au-dessus de l’autre (un portable sous un grand écran), au lieu de remonter sur celui du haut.
- Apparence : « Sur tous les écrans » coupé, tous les compagnons restent dans Ronnie (droïde, elfe, licorne, louveteau, Gérard, la horde de 10 h, Mathéo), et plus seulement le mouton ; leurs interrupteurs ne sont plus grisés.
- Suivi : un temps saisi peut aller jusqu’à 1000 h (pour décompter d’un coup un bloc d’heures déjà faites), au lieu de 24 h. Demande floor 0.25.0.
- macOS : Mathéo se pose sur le Dock là où il est, et tout en bas de l’écran à côté, au lieu de flotter à la hauteur du Dock sur toute la largeur. Il faut que Ronnie soit autorisé dans Accessibilité (Paramètres › Apparence le propose s’il ne l’est pas).

## [1.6.0] - 2026-11-18

### Nouveautés

- **Mathéo veille sur toi** : toutes les demi-heures, la plante verte te rappelle dans une bulle de boire un verre d’eau ou de bouger un peu (étirements, quelques pas, les yeux au loin, et les autres plantes du bureau à arroser), tour à tour, seulement quand tu es devant l’écran. Avec l’eau arrive un petit arrosoir vert à pomme de laiton : un clic dessus, il se soulève et arrose Mathéo, qui ferme les yeux de plaisir, des gouttes sur les feuilles. Oublie-le plusieurs fois et Mathéo dépérit, feuilles tombantes et jaunies, jusqu’au prochain arrosage. Le soir tard (après 23 h), il bâille, ses paupières tombent, des « z » s’envolent, et il t’envoie te coucher. Le vendredi après-midi, il met ses lunettes noires et te rappelle que le week-end approche. Après 2 h devant l’écran sans pause, il insiste en sautillant. Bien arrosé (3 fois dans la journée), il grandit : une feuille de plus tous les 5 jours, jusqu’à trois, puis une fleur rose au bout de 20. Il salue Gérard d’une feuille quand il passe, et se cache tout tremblant dans son pot quand la horde de 10 h traverse l’écran (« Ils sont partis ? »). Un clic sur lui donne un conseil tout de suite. Paramètres › Apparence › Les conseils de Mathéo pour les couper.
- **Mathéo se lance et se secoue** : lâché en plein mouvement, il s’envole en tournant sur lui-même, rebondit sur les bords de l’écran (« Aïe ! »), retombe et se redresse. Secoue-le vivement de gauche à droite : il proteste, puis se tait pendant 6 h, les yeux en croix et des étoiles qui tournent au-dessus de ses feuilles. Un clic sur lui le fait reparler.

## [1.5.0] - 2026-11-18

### Nouveautés

- **Statistiques d'usage anonymes** : Ronnie compte combien de fois servent ses fonctions (catégories ouvertes, serveurs SSH, bases et requêtes, bouton Claude, notes, suivi, jeux, commandes `ronnie …` de Claude), ses lancements, ses heures d'ouverture, sa version, le système et ses plantages, et les envoie au serveur floor toutes les demi-heures. Anonymes : un identifiant tiré au hasard, sans le compte, ni noms, chemins, serveurs ou contenus (le dossier personnel est retiré des rapports de plantage). Actives par défaut, à couper dans Paramètres › Général › Statistiques d'usage : ce qui n'était pas encore envoyé est alors oublié. Demande floor 0.23.0.
- **Game of Thrones, le louveteau blanc et Hodor** (par Jonathan) : avec le thème, un louveteau blanc trotte en bas de l'écran et s'assoit à mi-chemin pour hurler (Apparence › compagnons). Dans le tchat, un bouton envoie Hodor tenir la porte au milieu de l'écran de l'autre, comme le cochon qui danse ; il se débloque en finissant 3 niveaux de Pause Café, connecté avec son pseudo. Demande floor 0.22.1.

- **Suivi, un calendrier pour la date** : un clic sur le champ date d'un temps passé ouvre un petit calendrier, comme sur une page web (‹ › pour changer de mois, aujourd'hui entouré).
- **Suivi, des choix plus sobres** : les petites pastilles (Aujourd'hui / Hier, 15 min … 7 h) laissent la place à une barre segmentée, un seul cadre aux choix séparés par un trait fin. Les clients proposés sont maintenant de simples liens séparés par des points.
- **Des boutons à la façon macOS** : une face à peine plus claire que la fenêtre, un fin liseré, des coins arrondis de 6, plus rien qui grossit sous le pointeur ; plus clair au survol, encore un peu plus à l'appui (thèmes clairs : face blanche).
- **Les messages dans une carte** : les erreurs et les petites nouvelles (« exporté… ») ne s'écrivent plus en rouge tout en haut de la fenêtre. Elles s'affichent dans une carte flottante façon notification, rouge pour une erreur, de la couleur du thème pour une bonne nouvelle, qui disparaît d'elle-même.
- **Suivi, exporter les temps passés** : « Copier en CSV » devient un bouton « Exporter » qui enregistre un fichier CSV (lisible par Excel, accents compris) avec les saisies affichées, filtres compris.
- **Suivi, des fichiers et des images pour Claude** : dans l'onglet Claude d'un projet, le trombone joint des fichiers. On peut aussi les glisser sur l'onglet, ou coller une image du presse-papiers (ou des fichiers copiés dans le Finder) avec ⌘ V dans le champ. Ils s'affichent au-dessus du champ, chacun avec une croix pour le retirer, puis dans le message envoyé. Claude les lit, images et PDF compris.
- **Le menu d'un terminal au clic droit sur sa barre** : un clic droit sur la barre d'un panneau ouvre le même menu que la roue ⚙. Ce menu gagne « Barre du panneau », qui choisit les raccourcis affichés dans la barre de tous les panneaux : utilisation de Claude, dictée, liens des serveurs locaux, version de Node.js, GitHub / GitLab, Claude Code, fichiers, commandes, recherche, relance, et pour un serveur SSH reconnexion et santé.
- **La barre segmentée partout** : les onglets d'un mail et des journaux d'un projet, les filtres des tickets et des pull requests, « 1:1 / Ajuster » des images, le moteur d'une base (MySQL / SQL Server), Valeur / NULL / Défaut à l'insertion d'une ligne, et les choix de la recherche dans l'historique et des commandes enregistrées.

### Corrections

- Utilisation de Claude : après une remise à zéro anticipée d'une limite, le badge ne reste plus bloqué à l'ancien pourcentage (100 %). Le nouveau chiffre d'une session qui répond fait foi, et une session restée ouverte qui répète son ancien chiffre ne l'écrase plus.
- Claude Code sur un serveur : le bouton ne répond plus « Le terminal doit être à l'invite de commande » alors que l'invite est bien là. Un programme lancé avant dans le panneau (une session Claude…) avait laissé croire que le shell du serveur signalait lui-même son invite.
- Windows 11 : les effets sur tout l'écran ne montrent plus de cadres vides par-dessus les écrans (par Jonathan).

## [1.4.1] - 2026-11-18

### Nouveautés

- **Suivi de projets** : une nouvelle catégorie « Suivi » dans la colonne de gauche. Pour chaque projet (rangé par client), on note les tâches faites : la date, la durée tapée à la main (1h30, 1,5, 45m), ce qui a été fait, et à quoi c'est imputé. Une tâche peut être décomptée d'un compteur d'heures (le contrat du client), liée à un devis, offerte ou comprise dans la maintenance. Un projet peut avoir plusieurs compteurs d'heures, chacun avec son solde. Quand un compteur est soldé, Ronnie propose d'en ouvrir un nouveau. Les devis montrent le temps passé par rapport aux heures prévues. Tout est gardé sur floor avec le compte, et chaque projet se partage avec un collègue : admin, saisie des tâches ou consultation seule. À la première ouverture, Ronnie propose de reprendre les profils choisis comme projets. Un projet lié à un profil ouvre son onglet. Claude peut aussi saisir les tâches et créer projets, clients, compteurs et devis (`ronnie track`), et il propose de noter le travail qu'il vient de faire, sans jamais rien saisir sans accord. Demande floor 0.22.0.
- **Les titres bien en vue** : le titre gagné dans Lundi matin se voit maintenant à côté du nom dans les conversations du tchat et dans l'en-tête d'une conversation, et au-dessus du pseudo sur la carte de la barre latérale. Il se choisit aussi dans « Ton compte », sous le cadre. Demande floor 0.22.0.
- **Suivi, une interface refaite** : chaque projet a ses onglets Aperçu (chiffres, dernières saisies, répartition du temps, avancement des devis, note), Temps passé (groupé par jour, filtres par période, imputation et personne, recherche, copie en CSV pour la facturation), Devis, Compteurs, Équipe et Claude. La page des projets les montre en cartes par client, avec une recherche. On saisit dans des fenêtres claires, avec des raccourcis de date (aujourd'hui, hier) et de durée (15 min à 7 h).
- **Suivi, les devis découpés en tâches** : un devis se découpe en tâches et sous-tâches (trois niveaux), chacune avec son estimation, son état (à faire, en cours, fait) et sa description. Le temps saisi peut se rattacher à une tâche précise, et l'avancement remonte jusqu'au devis : temps passé sur l'estimation, tâches faites. Les tâches hors devis ont aussi leur place. La saisie peut cocher l'état des tâches.
- **Suivi, du texte mis en forme** : les descriptions (temps passé, tâches, devis, note du projet) s'écrivent en Markdown avec une barre d'outils : titres, gras, italique, barré, code, liens, listes, cases à cocher, citations et tableaux. Elles s'affichent mises en forme, et les cases se cochent d'un clic.
- **Suivi : converser avec Claude** : un onglet « Claude » sur la page d'un projet. On lui demande de réaliser une tâche, d'expliquer ou de vérifier quelque chose, ou de noter du temps. Il travaille dans le dossier du profil lié au projet, avec Claude Code. Il lit librement, mais avant d'écrire un fichier ou de lancer une commande, il demande l'accord (« Autoriser » / « Refuser »), sauf si l'on coche « Modifier les fichiers sans demander ». La conversation est gardée par projet, sur ce poste.
- **Comptes autorisés** : un nouveau compte n'a les fonctions en ligne (tchat, suivi, notes synchronisées, jeux et classements) qu'une fois autorisé par l'administrateur de floor. En attendant, Paramètres › Compte et la page Suivi le disent, et Ronnie vérifie toutes les minutes. Les comptes existants sont tous autorisés.
- **Suivi : reprendre les profils par groupe** : la fenêtre de reprise montre les groupes de profils, et la case d'un groupe (CAPLASER…) les prend tous, sous-groupes compris. Le client reprend le nom du profil.
- **Lundi matin, la pause à plusieurs** : Échap met la partie en pause pour toute la salle, et seul celui qui l'a mise la lève. Au bout d'une minute, les collègues peuvent l'exclure (sa partie compte jusque-là) et la partie reprend sans lui. Demande floor 0.17.1.
- **Lundi matin, le tchat** : dans la salle d'attente, et en partie avec les collègues (Entrée pour écrire, les messages s'effacent après quelques secondes ; toujours ouvert pour qui regarde).
- **Ronnie Corp, saison 2** (par Jonathan) : un jeu plus long, avec deux étapes après la bourse (« Géant de la tech », « Empire mondial »), des optimisations à rechercher sans fin, un conseil d'administration, des concurrents à racheter, des bureaux à l'étranger, des employés stars, une feuille de route par produit, et des talents et défis à la revente. Un nouvel onglet **Vie privée** gère l'argent perso, la famille, les biens, la santé et le stress du fondateur. Toutes les parties repartent du garage ; les records et les récompenses sont gardés. Une ancienne version de Ronnie ne doit plus ouvrir la même partie synchronisée.
- **Curseur, traînée et compagnons, dans Apparence** : un seul curseur à la fois (celui du système, la flèche Métal, le sabre laser, la baguette, l'épée ou l'agrafeuse), quel que soit le thème porté, et une seule traînée (aucune, étincelles ou billets). Chaque compagnon gagné s'y allume ou s'éteint, et un seul interrupteur, « Sur tous les écrans », les montre en dehors de Ronnie avec le curseur et la traînée. La page Récompenses ne fait plus que les lister, avec un lien vers Apparence.
- **Lundi matin, un hall plus grand que l'écran** : le hall s'étend avec un couloir, un local technique et le palier de l'ascenseur. La caméra suit le joueur, et une mini-carte (en haut à droite) montre l'étage, les joueurs, les zombies et l'objectif.
- **Lundi matin, des objectifs** : à la vague 3, le courant saute. L'étage est plongé dans le noir, chacun n'y voit que dans le cône de sa lampe, et il faut rallumer au tableau électrique du local technique. Tant que ce n'est pas fait, la vague ne finit pas et des zombies continuent d'arriver. Une consigne en haut de l'écran et une flèche au bord indiquent où aller.
- **Lundi matin, on quitte le hall par l'ascenseur** : après la dernière vague, il faut l'appeler, tenir pendant qu'il arrive, puis monter tous dedans pour gagner l'étage suivant.
- **Lundi matin, tous les étages plus grands**, chacun avec sa disposition :
  - **Open space** : une aile avec un couloir, le bureau du manager et la salle de réunion.
  - **Cantine** : une aile en dessous, avec la cuisine, un couloir et la réserve.
  - **Serveurs** : deux salles de baies côte à côte.
  - **Direction** : un étage en L, avec le bureau du DG.
  - **Toit** : deux tours séparées par le vide, reliées par deux passerelles étroites. À gauche l'héliport et la machinerie de l'ascenseur, à droite la terrasse et sa verrière. Les zombies montent par l'échelle de secours de la terrasse et doivent passer les passerelles. On tire par-dessus le vide.
- **Lundi matin, des objectifs à vagues fixes** : à la vague 7, le badge du manager à rapporter au lecteur ; à la 9, la salle de réunion à tenir pendant que des zombies entrent aussi par sa fenêtre ; à la 12, le gaz à couper en cuisine ; à la 18, trois baies à redémarrer ; à la 22, le dossier du DG à poser sur la table du conseil ; à la 24, son bureau à tenir ; à la 27, la fusée de détresse.
- **Lundi matin, des objectifs qui servent à quelque chose** : la consigne dit pourquoi, et chaque objectif rempli rapporte, annoncé en grand :
  - **Badge** : il ouvre l'armoire du manager, avec une arme et un gilet.
  - **Réunion tenue** : tout le monde est soigné.
  - **Gaz** : la cuisine saute et souffle les zombies autour.
  - **Baies redémarrées** : la sécurité pose une tourelle à chacune.
  - **Dossier du DG** : 100 tickets chacun.
  - **Bureau du DG tenu** : boucliers pleins et une arme.
  - **Fusée de détresse** : on la voit partir et éclater, et sa lumière rouge baigne la terrasse. L'hélico des secours passe ensuite et largue trousses, gilets et une arme en parachute.

  Demande floor 0.22.0.
- **Lundi matin, le toit sous l'orage** : nuit, pluie battante, éclairs qui frappent le paratonnerre, deux projecteurs qui balaient la terrasse, une enseigne néon « LUNDI MATIN » géante, des balises rouges, les feux de l'héliport qui tournent, et la ville tout en bas dans le vide.
- **Lundi matin, chaque étage son ambiance** :
  - **Hall** : le soleil du matin entre par la façade vitrée, de la poussière danse dans ses rayons, et la fontaine scintille.
  - **Open space** : refait en plateau moderne. Moquette claire, un tapis de couleur sous chaque îlot, des bureaux blancs à double écran et des chaises de couleur. Des rampes lumineuses (dont une qui grésille), un baby-foot, des poufs, une imprimante, des bibliothèques et une fontaine à eau. Des feuilles volent depuis la fenêtre cassée.
  - **Cantine** : des suspensions cuivrées qui se balancent au-dessus des tables, des feux allumés et de la vapeur en cuisine, des distributeurs qui brillent.
  - **Serveurs** : un sous-sol sombre, le bleu froid des allées entre les baies, des gyrophares rouges, une brume au ras du sol.
  - **Direction** : le coucher de soleil par les baies, deux lustres au-dessus de la table du conseil, la ville vue d'en haut dans le vide, et l'aquarium du DG.
- **Lundi matin, des sorties d'étage jouées** :
  - de l'open space et de la direction, par l'escalier ;
  - de la cantine, quand le sol cède et qu'on tombe au sous-sol des serveurs ;
  - des serveurs, par le monte-charge.
- **Lundi matin, des armes rééquilibrées** : l'extincteur, les confettis, le tampon, le scotch, la plante et le vidéoprojecteur ont chacun un vrai rôle face à l'agrafeuse et au lance-post-it.
- **Lundi matin, la progression des succès** : chaque succès pas encore obtenu montre où on en est (« 12/50 relèves », une fine barre).
- **Lundi matin, le bon boss annoncé** : une vague de boss dit lequel arrive (avant, elle annonçait toujours le DRH).
- **Lundi matin, l'armure** : les zombies laissent parfois un gilet (un boss, toujours) qui recharge une barre de bouclier (50 au plus). Une morsure entame le bouclier avant la vie.
- **Lundi matin, plus de sensations** :
  - **combat** : les zombies clignotent quand ils sont touchés ; un voile rouge et une secousse quand on est blessé ; un compteur de combo ; « Dernier zombie ! » ;
  - **boss** : une barre de vie à leur nom en haut de l'écran, et ils enragent à mi-vie (plus rapides, en rouge) ;
  - **étages** : un fondu au noir pour changer d'étage (un éclair blanc quand le sol cède), et le nom des pièces peint au sol.
- **Lundi matin, des décors plus vivants** : chaque pièce a son sol (parquet du manager, moquette de la salle de réunion, carrelage de la cuisine, béton de la réserve, tapis du DG, gravier de la terrasse, couloirs avec leur tapis et leurs lumières), des feuilles, taches de café, post-it et câbles traînent par terre, les personnages marchent, et les yeux des zombies brillent dans le noir (rouges quand un boss enrage).
- **Lundi matin, à plusieurs** :
  - **repère** : la touche G pose un repère que tout le monde voit (« viens ici ! ») ;
  - **coéquipiers** : ceux hors de l'écran sont indiqués au bord, avec leur nom ;
  - **tchat** : il reste affiché pendant la pause ;
  - **pause** : elle annonce l'objectif de la vague suivante.
- **Lundi matin, seul** : les objectifs sont plus doux (moins longs à tenir, moins de zombies pendant l'attente).
- **Lundi matin, une arme ramassée** est à soi sans passer en main : le message donne sa touche pour la prendre.
- **Lundi matin, la machine à café à côté du jeu** : pendant la pause, la machine à café s'affiche dans une colonne à gauche du terrain au lieu de le recouvrir. Le terrain est décalé d'autant toute la partie, pour ne pas bouger à chaque pause.
- **Lundi matin, prêt pour la vague** : pendant la pause café, un encart en bas du terrain rappelle qu'Espace te met prêt pour la vague suivante, avec combien sont prêts et dans combien de temps elle part.

### Corrections

- Tchat : le surnom donné à un collègue reste affiché après un redémarrage de Ronnie ou une reconnexion (son pseudo revenait à la place).
- Barre latérale : dans une fenêtre basse, la liste (serveurs SSH, profils…) ne passe plus sous le décor du thème en transparence. Le décor n'apparaît que s'il reste de la place au-dessus pour la liste.
- Linux : l'icône de Ronnie ne clignote plus quand on réduit la fenêtre alors que tout a été lu. Ronnie ne demande plus l'attention quand sa fenêtre est au premier plan, et il la retire dès qu'on y revient.
- Lundi matin : si le serveur redémarre pendant une partie, Ronnie ne reste plus figé sur « Connexion perdue » : il revient à l'accueil et dit que la partie a été perdue.

## [1.3.0] - 2026-11-17

### Nouveautés

- **Ronnie Corp, l'onglet Joueurs** : les boîtes des autres telles qu'ils les ont laissées (étape, valorisation, effectif, produits, solde par minute, record, étoiles) et quand ils sont passés pour la dernière fois.
- **Ronnie Corp, l'onglet Récompenses** : tout ce que le jeu débloque, ce qu'il faut faire pour l'avoir et où tu en es.
- **Ronnie Corp, ce que ton choix a donné** : après un imprévu, une fenêtre montre ce qui s'est passé et les chiffres qui ont bougé (trésorerie, réputation, moral, utilisateurs, dette…).
- **Ronnie Corp, une équipe rangée** : en trois blocs (Tech, Pilotage, Support), triée par métier, avec la répartition des devs entre contrats, produits, recherche et refacto.
- **Ronnie Corp, combien en prendre** : chaque rôle affiche combien sont utiles (« 2/5 utiles » pour les commerciaux, par exemple), avec au survol ce que chacun rapporte, sur l'équipe comme sur les candidats.
- **Ronnie Corp, des rôles en pause** : les rôles qui jouent tout seuls (RH, commerciaux, chef·fe de projet, CTO, office manager, product owner, assistant·e) se mettent en pause 5 minutes ou jusqu'à reprise, pour faire les choses toi-même.
- **Ronnie Corp, des RH plus malignes** : elles recrutent d'abord les rôles qui manquent (commerciaux jusqu'à 5, chefs de projet, QA, DevOps, RH), jamais plus que ce qui est utile.

### Corrections

- Ronnie Corp : « Il faut une place de produit » dit maintenant comment en avoir une (l'étape suivante qui en donne, ou fermer un produit).
- Ronnie Corp : le « ? » du tutoriel est centré.

## [1.2.1] - 2026-11-16

### Nouveautés

- **Les promeneurs restent sur ton écran si tu veux** : dans les réglages des récompenses, sous le mouton, le droïde, Gérard, Dobby, la licorne et la horde, « Sur les autres écrans aussi » (activé par défaut). Décoché, il ne passe que sur l'écran où est le pointeur. Merci à Jonathan !
- **Ronnie Corp, la dette technique expliquée** : passe le pointeur sur « Dette tech. » en haut pour voir ce qu'elle te coûte en ce moment, ce qui la fait monter et comment la faire baisser.

### Corrections

- Plus de grand carré blanc sur les autres écrans quand un promeneur y passe.

## [1.2.0] - 2026-11-16

### Nouveautés

- **Ronnie Corp**, un nouveau jeu dans Jeux : monte ta boîte, d'un garage tout seul jusqu'à la licorne cotée en bourse. Embauche, décroche des contrats, lance tes produits SaaS, aménage les bureaux, choisis ta politique (télétravail, crunch, salaires…) et laisse tes managers faire tourner la boutique. La boîte continue sans toi quand le jeu est fermé, et se synchronise entre tes machines. Revends-la pour des étoiles qui te donnent un bonus pour la suivante. Pas de limite de temps de jeu, il tourne tout seul. Merci à Jonathan !
- **Ses récompenses** : une traînée de billets derrière le pointeur (petite entreprise), le thème **Wall Street** (grande entreprise), une licorne qui galope en bas de l'écran (licorne), le cadre d'avatar **ticker doré** (en bourse ou revendue une fois) et le **chèque géant** à envoyer dans le tchat (revendue une fois).
- **Dobby** : gagné avec Gryffondor, l'elfe de maison traverse de temps en temps le bas de l'écran et s'arrête pour agiter sa chaussette.

### Corrections

- Les effets sur tout l'écran ne passent plus sur un film en plein écran sur un Mac à encoche, ni sur aucun écran en plein écran (pas seulement celui du pointeur).

## [1.1.1] - 2026-11-13

### Corrections

- Réglages › Compte : « Synchroniser mes notes » reste bien coché, au lieu de se décocher aussitôt.
- L'écran de démarrage n'affiche plus l'avertissement « version alpha ».

## [1.1.0] - 2026-11-13

### Nouveautés

- **Ronnie sur ton téléphone** : une app web à ouvrir sur https://185.245.143.130/floor/app/ puis à ajouter à l'écran d'accueil. Le tchat (avec notifications), les jeux, les classements, tes notes chiffrées et ton profil. Merci à Jonathan !
- **Lundi matin, les grades** : chaque grade de ta carrière donne sa tenue (badge, cravate, casque, veste, lunettes de soleil… jusqu'au doré du PDG) et un avantage en plus de ceux d'avant : prime d'embauche, caisse de tourelle, réunion d'équipe, note de service (touche E), place de parking, voiture de fonction, parachute doré. Tout est détaillé dans la rubrique « Les grades ».
- **Lundi matin, la caisse de tourelle** : à partir de CDI, un zombie en lâche parfois une. Reste 3 s dessus : une tourelle tire 10 s sur tout ce qui entre dans son périmètre.
- **Lundi matin, chacun ses tickets resto** : tu gagnes ceux des zombies que tu abats et tu les dépenses toi-même à la machine à café.
- **Lundi matin, l'accueil en rubriques** : à côté de la carte pour jouer, clique sur Carrière, Les grades, Bestiaire, Comment jouer, Récompenses ou Classement.
- **La page d'un jeu reste ouverte une fois ta partie de la demi-journée jouée** : classements, salons et règles se consultent toujours, un bandeau dit quand le jeu revient. À Lundi matin, tu peux même regarder les parties des collègues.
- **Les effets sur tout l'écran arrivent sous Linux**, et passent sur tous les écrans sous Windows aussi.
- **La colonne de gauche garde son titre en haut** (« Jeux », « Fichiers / Git », « Notes »…) pendant que la liste défile, avec une barre de défilement bien visible.

### Corrections

- Lundi matin : le bandeau des armes ne cache plus le coin en bas à gauche du terrain, et regarder une partie ne compte plus comme ta partie de la demi-journée.
- Dans la liste des jeux, le record ne passe plus sur le nom du jeu.

## [1.0.0] - 2026-11-13

Ronnie est prêt pour la prod.

### Nouveautés

- **Lundi matin**, un nouveau jeu : survis aux vagues de zombies de bureau, seul ou jusqu'à 4 collègues, en montant les six étages de la tour jusqu'au Comité de direction sur le toit. Des boss, des armes de bureau, une carrière, des succès et des titres à porter dans le tchat, et des récompenses à débloquer. Tu peux aussi regarder la partie d'un collègue.
- **Mathéo**, une plante verte en pot à débloquer à Riff Hero (5 chansons jouées jusqu'au bout) : il s'installe en bas de l'écran, en dehors de Ronnie aussi. Attrape-le à la souris pour le poser ailleurs, même sur un autre écran : lâché en l'air, il retombe.
- **Les effets sur tout l'écran passent sur tous tes écrans** : la horde de 10 h les traverse tous à la fois, le mouton, le droïde et Gérard se baladent chacun sur l'un d'eux. Le droïde fait des petits sauts sur ses propulseurs, le mouton bêle. Rien ne s'affiche quand une app est en plein écran (un film, un jeu).
- **Une récompense débloquée dit ce qu'elle est** et où l'activer, sur la page du jeu et dans Paramètres › Récompenses. Riff Hero affiche ses récompenses sur sa page.
- **Tchat** : l'icône d'un groupe se change d'un clic sur sa tête, son nom d'un clic dans l'en-tête ; « ⌘ F » ouvre la recherche de la conversation ; les smileys tapés en texte (:) ;) <3 ^^…) deviennent des emoji ; ton statut est une pastille à côté du titre.
- **Claude crée et lance tes projets PHP** : il les enregistre, installe ce qu'il faut (PHP, nginx, MySQL ou MariaDB, toujours avec ton accord) et démarre chaque partie d'un projet dans un même onglet, un pane par partie.

### Corrections

- Les pointeurs des thèmes (baguette, sabre, épée, agrafeuse) ne remplacent plus que la flèche normale : sur le bord d'une fenêtre, un lien ou du texte, le pointeur du système revient.
- Clavier AZERTY : « ⌘ 4 » change bien d'onglet, et les touches 1 à 9 des jeux marchent toutes.
- Terminal (macOS) : les touches mortes marchent (^ puis e donne ê).
- macOS : la mise à jour marche aussi quand Ronnie a été lancé depuis le dossier où il a été téléchargé.
- Dans la colonne de gauche, la liste ne passe plus par-dessus la scène du thème, et les Marcheurs blancs restent dans leur panneau.
- Tchat : une image ouverte en grand est centrée, un collègue n'est plus listé deux fois, la molette ne reste plus bloquée sur un message.
- Ronnie.io : le record compte aussi quand la partie se finit en quittant la page.

## [0.47.1] - 2026-11-12

### Nouveautés

- **Le cadre d'avatar Holo** se débloque maintenant en attrapant les 38 cartes de la pêche aux talents, brillantes ou non.

### Corrections

- La série de jours d'affilée (thème Gryffondor) ne retombe plus à 1 quand tu passes d'un poste à l'autre, par exemple le PC du boulot en semaine et celui de la maison le soir. Merci à Jonathan !
- macOS : avec la baguette, le sabre laser ou l'épée en dehors de Ronnie, le pointeur du système est bien caché (les deux s'affichaient à la fois).

## [0.47.0] - 2026-11-10

### Nouveautés

- **Tes notes sur tous tes postes**, chiffrées : dans Paramètres › Compte, « Synchroniser mes notes » (désactivé au départ) garde tes notes, leurs dossiers, leurs images et leurs pièces jointes sur le serveur avec ton compte. Elles partent chiffrées sur ton poste : le serveur ne peut pas les lire. La clé est protégée par le mot de passe de ton compte : sur un autre poste, il suffit de te connecter (ou de le retaper une fois) pour tout retrouver. Si une note a été modifiée sur deux postes, c'est la modification la plus récente qui gagne.
- **Ton statut dans le tchat** : un clic sur le point à côté du titre « Tchat » pour être en ligne (au départ), occupé (ni notifications, ni wizz, ni cochon des autres, et un point orange chez eux) ou hors ligne (tu disparais de la liste des connectés, mais tu reçois toujours les messages). Il est le même sur tous tes postes.
- **Les noms que tu donnes à tes contacts** te suivent sur tous tes postes.
- **Les effets des récompenses sur tout l'écran** (macOS, Windows), en dehors de Ronnie aussi : la traînée du pointeur, la baguette, le sabre laser, le mouton et le droïde en bas de l'écran. Un interrupteur sous chaque récompense, désactivé au départ. Avec la baguette ou le sabre, le pointeur du système est caché partout sur macOS.
- **Game of Thrones a son pointeur** : une épée d'acier à la garde dorée. Chaque thème qui a son propre pointeur (Ronnie Métal, Star Wars, Gryffondor, Game of Thrones) a un interrupteur pour l'avoir dans Ronnie.
- **Ajouter un serveur SSH en ligne de commande** : `ronnie ssh add prod deploy@10.0.0.5:2222 --key ~/.ssh/id_ed25519 --group Clients` (et `ronnie ssh` pour la liste). Aucun mot de passe ne passe par là : pour un serveur à mot de passe, tu le saisis dans Ronnie. Claude peut aussi en ajouter quand tu le lui demandes. `ronnie` se tape maintenant tel quel dans les terminaux de Ronnie.

### Corrections

- Tchat : une conversation lue sur un autre poste n'apparaît plus comme non lue.
- Tchat : « ⌘ V » avec une image dans le presse-papier la colle à tous les coups, même en lâchant ⌘ avant V.

## [0.46.0] - 2026-11-10

### Nouveautés

- **Ta progression dans les jeux suit ton compte** : records, déblocages, thèmes gagnés et toute la pêche aux talents (cartes, brillantes, appâts, budget, canne) sont les mêmes sur tous les postes où tu es connecté. Ce que tu fais sur chaque poste s'additionne, rien ne s'écrase, et ce que tu avais déjà gagné de chaque côté est mis en commun à la première synchro. Merci à Jonathan !
- **Claude Code sur un serveur SSH** : un bouton Claude dans la barre du terminal SSH lance Claude Code sur le serveur, dans le dossier courant, et l'installe s'il n'y est pas (tu t'y connectes une fois par serveur). À la fin, les conversations sont rapatriées sur ton poste et effacées du serveur. Comme en local, le bouton liste les conversations de ce dossier pour en reprendre une, la renommer ou la supprimer.

### Corrections

- La liste des notifications de la cloche est plus haute : on en voit plusieurs d'un coup sans avoir à défiler.

## [0.45.0] - 2026-11-07

### Nouveautés

- **Pause Café**, un nouveau jeu : les stagiaires traversent l'open space et il faut les amener jusqu'à la machine à café. Dix niveaux, avec à chaque fois un nombre limité de postes à donner (manager, DevOps, comptable, parapluie) et de stagiaires à faire arriver avant la fin du temps. Pause avec P, recommencer avec R ; tes meilleurs scores vont au tableau en ligne. Merci à Jonathan !
- **Le thème Game of Thrones**, débloqué en finissant 3 niveaux de Pause Café : le titre entre deux épées, des fenêtres de fer et d'or, le Mur sous la neige dans la colonne de gauche avec ses Marcheurs blancs, et un dragon qui pique de temps en temps. Merci à Jonathan !
- **Le cochon qui danse dans le tchat** : un bouton à côté du wizz, débloqué par une partie de Backstage à 1 000 points ou plus. Le cochon danse 5 secondes au milieu de l'écran de tout le monde dans la conversation. Merci à Jonathan !
- **L'agence, à la pêche aux talents** : tes candidats en double s'y placent chez des clients contre du budget (un exemplaire de chaque carte et les brillantes restent au vivier). Le budget achète quatre cannes de plus en plus efficaces : les candidats difficiles ralentissent, la barre s'allonge, les contre-offres raccourcissent.

### Corrections

- À la pêche aux talents, les candidats les plus difficiles ne bougent plus trop vite pour que la barre les suive.

## [0.44.0] - 2026-11-06

### Nouveautés

- **La pêche aux talents**, un nouveau jeu : tu es RH au bord d'un étang de candidats. Tu vises à la souris, tu lances, tu attends que ça morde (gare aux fausses touches), puis tu gardes le candidat dans la barre jusqu'à l'embaucher. 38 cartes à collectionner, de la commune à la légendaire, dont une brillante de temps en temps : le stagiaire, la comptable, le DevOps, les secrétaires, l'hôtesse d'accueil, l'agent d'entretien, le mouton à cinq pattes… Chacun mord à ses heures, au large les plus rares. Des bancs de bulles et des salons de l'emploi font mordre plus vite, des appâts (tickets resto, télétravail, salaire +10 %) attirent certains profils, et un cabinet concurrent tente parfois une contre-offre. Les collègues qui pêchent en même temps sont sur la berge, avec leurs prises. 10 embauches par demi-journée de travail.
- **Bug Hunt**, un nouveau jeu : les bugs descendent en rangs vers la prod, écrase-les avant qu'ils l'atteignent. Des correctifs à attraper, et toutes les cinq vagues un boss, le Heisenbug.
- **Des récompenses à gagner dans les jeux**, toutes réunies dans Paramètres › Récompenses avec un aperçu de chacune, ta progression, et un bouton pour les utiliser :
  - le thème **Open space** à 30 000 points sur une chanson de Riff Hero ;
  - le **mouton à cinq pattes**, qui se balade en bas des terminaux, avec la carte légendaire de la pêche ;
  - le badge **Chasseur de têtes** à 100 embauches ;
  - la **traînée d'étincelles du pointeur** à 1 000 m à Ronnie Run ;
  - des **cadres d'avatar** animés à Bug Hunt (Glitch, Essaim, Circuit) et le cadre Holo pour toutes les cartes brillantes ;
  - le thème **Gryffondor** en ouvrant Ronnie 7 jours d'affilée.
- **Le thème Gryffondor** : un curseur baguette qui laisse des étincelles et lance parfois un sort, le château la nuit au bord du lac avec ses fenêtres allumées, des bougies flottantes, le Vif d'or, un hibou, des feux d'artifice et un Patronus, le blason au lion, les pas de la Carte du Maraudeur en bas des terminaux, et une ouverture en musique.
- **La page des jeux tient dans la fenêtre**, et chaque jeu montre ce qu'il reste à y débloquer.
- **Des toasts quand une récompense se débloque** (le wizz du tchat au démineur, les boutons Claude au Puissance 4…).
- **Les paramètres réorganisés** : rangés en quatre groupes, avec moins d'entrées. Les thèmes à décor sont à part, dans « Thèmes spéciaux ». L'import des serveurs depuis ~/.ssh/config ou PuTTY passe dans le menu « + » de la section SSH.
- **Mes projets PHP, deuxième version** : recherche, tri, favoris et groupes ; import des bases du logiciel Local et de n'importe quel .sql ; temps restant des imports et des copies ; les logs d'un projet dans leur fenêtre ; Xdebug sous Windows ; recherche dans les tables d'une base. Merci à Jonathan !
- **Nouveau WordPress** : un formulaire avant de le créer (son nom, sa version de WordPress, de PHP et de base de données).
- **Les projets sur Mac** : nginx et MySQL s'installent aussi sur macOS.

### Corrections

- Le thème Jurassic Park se débloque à 4 000 points à Ronnie.io, au lieu de 5 000.
- Un import .sql raté ne laisse plus de base vide derrière lui, et la fenêtre d'import des bases de Local ne se fige plus sous Windows.

## [0.43.0] - 2026-11-05

### Nouveautés

- **Larsen**, une bataille navale sur scène, dans les Jeux : chacun installe son matériel en secret (mur d'amplis, batterie, table de mixage, clavier, guitare ; un clic pose une pièce, R la tourne, ou tout au hasard), puis on envoie du larsen chacun son tour sur la scène de l'autre. Contre l'ordinateur en Facile, Moyen ou Difficile, ou en ligne à deux, avec invitations, tchat, revanche et tableau des victoires. Merci à Jonathan !
- **Le thème Star Wars**, débloqué à Larsen en battant l'ordinateur en Difficile, ou quelqu'un en ligne : sabres laser sous le pane actif et sur l'onglet ouvert, duel au-dessus des paramètres, champ d'étoiles, Étoile de la Mort et droïde en bas de la colonne de gauche, et le saut en hyperespace quand on le choisit. Merci à Jonathan !
- **Le Président**, un jeu de cartes de 3 à 6 joueurs : contre l'ordinateur en Facile, Moyen ou Difficile, ou en ligne à une table, avec salle d'attente, invitations et tchat. Merci à Jonathan !
- **Rechercher dans la vue fichiers** : le bouton 🔍 d'un panneau, ou ⌘ F, cherche dans son dossier et tous ses sous-dossiers, sur l'ordinateur comme sur un serveur. Par nom (un bout de nom, ou un motif comme `*.php`), ou dans le texte des fichiers avec « Dans le contenu » : la ligne trouvée s'affiche, et le fichier s'ouvre à cette ligne. Les fichiers cachés et `node_modules` sont ignorés, sauf si les fichiers cachés sont affichés. Sur un serveur, la recherche passe par ses propres commandes, rapides même sur de gros dossiers.
- **Le clic droit dans les notes et l'éditeur de fichiers** : couper, copier, coller (une image aussi, dans une note) et tout sélectionner.
- **⇧ Entrée va à la ligne dans Claude Code**, quand il tourne dans un pane, comme ⌥ Entrée.
- **Le tchat s'ouvre sur la dernière conversation affichée**, même après avoir relancé Ronnie, au lieu d'une page vide.

### Corrections

- Le récap de la semaine suit toutes les consignes données à Claude (y compris sur la façon d'écrire), laisse de côté les parties de la note qu'elles nomment, et nomme un projet par le groupe de ses onglets dans la colonne de gauche. Une note de semaine supprimée, ou des consignes changées, la font réécrire en entier.
- La barre d'un message du tchat se place au-dessus de sa bulle, sans la recouvrir.

## [0.42.0] - 2026-11-03

### Nouveautés

- **Une notification quand Claude a écrit le récap d'une journée** dans la note de la semaine : un clic l'ouvre.
- **Nettoyer une note avec Claude** : le bouton Claude de la barre d'outils des notes corrige les fautes et les tournures, et lui donne une jolie mise en page, si Claude Code est installé. Une flèche permet de revenir au texte d'avant.
- **Les boutons Claude se débloquent au Puissance 4** : corriger un message du tchat et nettoyer une note demandent d'avoir joué une partie en ligne contre un collègue, jusqu'au bout.
- **Ce qu'un jeu permet de débloquer**, sur sa page : une pastille en bas à gauche, et au survol, chaque déblocage avec sa condition et où tu en es (le thème Ronnie Métal à Speed Metal, Jurassic Park à Ronnie.io, le wizz au démineur, les boutons Claude au Puissance 4).
- **Cacher une catégorie d'un clic droit** sur son icône, dans la colonne de gauche. Elle se réaffiche dans Paramètres › Apparence.
- **Claude peut modifier une note** depuis son terminal (`ronnie note --edit` ou `--append`), et plus seulement en créer.

### Corrections

- La barre des réactions n'apparaît plus quand la souris passe dans le vide à côté d'un message, seulement sur le message.

## [0.41.0] - 2026-11-03

### Nouveautés

- **Répondre à un message** : il est cité au-dessus de ta réponse, et un clic sur la citation y ramène.
- **Modifier et supprimer tes messages** : depuis la barre qui apparaît au survol, ou ↑ dans le champ vide pour reprendre le dernier. Un message modifié le dit ; un message supprimé laisse « Message supprimé » à sa place, chez tout le monde.
- **Épingler un message** pour 1 heure, 3 heures, 24 heures ou une semaine : les messages épinglés s'affichent en haut de la conversation, avec qui les a épinglés et pour combien de temps encore.
- **Rechercher dans une conversation**, dans tout son historique (les noms de fichiers aussi) : un clic sur un résultat y mène.
- **« Vu »** sous ton dernier message quand l'autre l'a lu (dans un groupe : par qui).
- **Les liens cliquables, avec leur aperçu** : le titre, la description et l'image de la page sous le message. C'est le serveur qui lit la page, pas l'ordinateur de chacun.
- **Les médias d'une conversation** : toutes ses images et tous ses fichiers dans une fenêtre, depuis l'icône de l'en-tête (avec Rechercher, Wizz, Supprimer…).
- **La fiche d'un collègue**, en cliquant sur son avatar : sa photo en grand, et un **surnom** à lui donner, rien que pour toi. Il remplace son pseudo partout chez toi, et lui n'en sait rien.
- **Corriger un message avec Claude** : le bouton Claude du champ corrige les fautes et les tournures de phrase avant l'envoi, si Claude Code est installé.
- **Une notification** quand quelqu'un t'ajoute à un groupe ou quitte l'un des tiens.
- **Le wizz**, comme sur MSN : le bouton Wizz d'une conversation fait trembler la fenêtre de Ronnie chez l'autre pendant 2 secondes, et la ramène au premier plan, même réduite dans le Dock, ouverte sur la conversation d'où vient le wizz. Il se débloque en gagnant une partie de démineur, et part au plus une fois toutes les 10 minutes par conversation.
- **Supprimer une conversation à deux** : elle est effacée pour vous deux sur le serveur, avec ses messages et ses fichiers.

### Corrections

- ⇧ Entrée va bien à la ligne au lieu d'envoyer le message.
- Le champ grandit avec les longues lignes, pas seulement avec les retours à la ligne.
- Une bulle a la largeur de son texte ; les réactions ne laissent plus de grand vide sous un message.
- ⌘ V envoie l'image du presse-papier même quand du texte l'accompagne, et les fichiers copiés dans le Finder.
- Un pseudo changé s'affiche aussitôt chez les autres.
- La barre des réactions ne passe plus par-dessus les fenêtres (compte, GIF) et ne se ferme plus quand on va dessus.

## [0.40.0] - 2026-11-03

### Nouveautés

- **Le tchat entre collègues**, dans sa catégorie de la colonne de gauche : des conversations privées et des groupes (créés même seul, les membres ajoutés ensuite, renommés, quittés). Tous les collègues sont listés, ceux en ligne d'abord, et on peut écrire à quelqu'un d'absent : il le lira en revenant. Les messages sont en bulles, les non-lus comptés et notifiés.
- **Les emojis en couleur** : un sélecteur (recherche en français et en anglais, catégories, récents, couleurs de peau), l'autocomplétion en tapant `:nom`, les emojis seuls affichés en grand, et les **réactions** aux messages, au survol.
- **Les GIF** : le bouton GIF du champ montre les tendances et cherche parmi ceux de KLIPY ; ils sont animés dans le tchat, comme ceux que tu envoies depuis ton ordinateur.
- **Les images et les fichiers** dans le tchat : le bouton +, un glisser-déposer ou ⌘ V pour une capture d'écran. Seuls les images, PDF, textes et documents Office passent, contrôlés par le serveur ; ils sont gardés 3 mois.
- **De vrais comptes** : un pseudo et un mot de passe, une connexion qui reste sur chaque machine tant que tu t'en sers, un avatar à toi. Ton compte, dans Paramètres › Compte ou en bas de la colonne du tchat et des jeux. Ronnie te le propose au premier lancement.
- **La page de téléchargement** de Ronnie, pour macOS, Windows et Linux, à donner aux collègues : Paramètres › À propos.
- **Mes projets, pour remplacer WAMP** : une nouvelle catégorie où chaque site PHP est servi par Ronnie à l'adresse `http://<nom>.localhost:8080`, avec sa propre version de PHP et son serveur de base de données. PHP, nginx, MySQL et MariaDB s'installent dans la catégorie Dev, sans rien toucher au système sous Windows. Plusieurs projets tournent en même temps, chacun sur son PHP. WAMP s'importe en un clic depuis les bases de données : les mêmes versions de MySQL et MariaDB, ses réglages, ses données, et chaque projet relié à sa base. Testé sous Windows ; macOS et Linux restent à essayer. Merci à Jonathan !

### Changements

- **Ronnie et ses services déménagent sur un nouveau serveur.** Les comptes, les pseudos et les classements repartent de zéro : choisis ton pseudo à nouveau au premier lancement.
- **Les mises à jour viennent de ce serveur**, et chaque version est signée : Ronnie refuse d'installer une archive qui ne l'est pas.
- **Le récap de la semaine** complète le lendemain une journée écrite trop tôt (le travail avec Claude ailleurs et les commits du soir y entrent), nomme les sous-dossiers avec leur projet (**monsite/Backend**), et prend des consignes pour Claude dans Paramètres › Claude Code (renommer un projet, en ignorer un). Merci à Jonathan !

## [0.39.0] - 2026-10-30

### Nouveautés

- **Les classements restent affichés quand la limite de jeu est atteinte** : sous le message qui dit quand le jeu revient, chaque jeu montre son classement en ligne (celui du niveau choisi pour Riff Hero, les victoires pour Puissance 4, les meilleures masses pour Ronnie.io).
- **Ouvrir une catégorie dans une nouvelle fenêtre** : clic droit sur son icône dans la colonne de gauche. Pour les terminaux locaux, ça ouvre un nouveau terminal.

### Changements

- **Riff Hero joue la musique de Speed Metal**, et ses morceaux suivent son tempo.
- **Speed Metal retrouve sa première liste de mots**, plus courte.
- Les classements de Ronnie.io, Speed Metal et Ronnie Run repartent de zéro, ces jeux ayant changé.

## [0.38.0] - 2026-10-30

### Nouveautés

- **Le récap de la semaine dans les notes**, pour la réunion du mardi : chaque soir (18 h par défaut), Ronnie ajoute la journée à la note de la semaine (de mardi à mardi, dans le dossier « Récaps ») et réécrit le bilan de la semaine en dessous. Pour chaque projet : le temps passé et tes commits du jour, rangés selon où ils en sont (🚀 en prod, 🛠️ en dev, 💻 pas encore poussés), et le travail pas encore commité. Puis les chiffres du jour : commits et lignes, demandes à Claude, tokens et ce qu'ils coûteraient à l'usage, compte par compte, et un ordre de grandeur écolo. Les jours où Ronnie était fermé sont rattrapés depuis git et les sessions de Claude, et ce que tu retouches dans la note reste à toi. Désactivé par défaut, dans Paramètres › Claude Code. Merci à Jonathan !

### Changements

- Les fichiers cachés sont toujours affichés dans l'arborescence des fichiers ; le bouton pour les masquer disparaît.

## [0.37.0] - 2026-10-29

### Nouveautés

- **Le bouton Claude en haut des terminaux** : il lance Claude Code dans le pane ou, si tu y as déjà discuté avec Claude dans ce dossier, liste les conversations (titrées, les plus récentes d'abord, avec une recherche) pour en reprendre une ou en commencer une nouvelle. Au survol, le crayon renomme une conversation et la corbeille la supprime. Si Claude tourne déjà dans le pane, la conversation choisie prend sa place ; si c'est un autre programme, elle s'ouvre dans un nouveau pane à côté.
- **Claude pilote Ronnie depuis son terminal** : il liste les panes et les profils, lance une commande dans un nouveau pane, tape dans un pane, le déplace, le renomme ou le ferme, change sa version de Node.js, crée des onglets et des profils, lit tes notes et les mails de la boîte de test. Quand il veut te montrer quelque chose (un fichier, une note…), il le propose dans une notification à accepter. Il lance aussi les processus longs (un serveur de dev…) dans un pane plutôt qu'en arrière-plan.
- **Claude ajoute des notes** : ce qu'il écrit pour toi arrive dans tes notes, avec une notification qui y mène.
- **Claude installe Node.js par son nom** (latest, lts, 22…) et connaît les versions de nodejs.org ; sur un nouveau projet, il propose la plus récente.
- **La cloche des notifications**, au-dessus des ressources du système : elle garde celles que tu n'as pas vues (aussi celles arrivées quand Ronnie était derrière une autre fenêtre). Chacune s'en va dès que tu as vu ce dont elle parle, que tu l'as suivie ou fermée ; sans notification, la cloche disparaît.
- **Les nouveautés dans les réglages** : l'historique des versions, la plus récente d'abord, aussi depuis le menu Ronnie et d'un clic sur le numéro de version sous les catégories. Les contributeurs passent dans À propos.

## [0.36.0] - 2026-10-29

### Nouveautés

- **Les pull requests dans la vue git** (les merge requests sur GitLab) : un onglet qui montre pour chacune ses vérifications, ses reviews et ses commentaires, et ses fichiers comparés côte à côte. Depuis l'onglet, tu peux commenter, approuver, fusionner, fermer, rouvrir ou récupérer la branche.
- **Voir les images sans les télécharger** dans les fichiers, en local comme sur un serveur : Entrée, Espace ou « Aperçu », puis ← → pour passer d'une image à l'autre dans le dossier, avec zoom et déplacement. Boutons Supprimer (⌘ ⌫ / Suppr) et Renommer (F2) ; après une suppression, l'image suivante s'affiche.
- **Riff Hero en trois niveaux** : Facile, Moyen et Difficile, chacun avec son morceau, le même pour tout le monde, et son classement en ligne. Les battles gardent leur morceau. Merci à Jonathan !
- **Ronnie Run plus dur** : plus rapide, des projecteurs dès 20 m (on ne peut plus sauter par-dessus), deux flight cases empilées qu'on ne passe qu'avec un saut maintenu, des obstacles par paires et des écarts de plus en plus serrés. Merci à Jonathan !
- **Fermer tous les onglets d'un coup** : une croix à côté du « + » des serveurs SSH et de la barre des terminaux, après confirmation.
- **Réglages réorganisés** : la page Général est découpée en pages Terminal, Claude Code et Sauvegarde ; les options de la colonne de gauche passent dans Apparence, la santé des serveurs dans SSH.
- **La page Fonctionnalités à jour** (git, outils de dev, Claude Code, notes, jeux, téléchargements, sauvegarde…), avec une carte Contributeurs qui renvoie au GitHub de chacun.

### Corrections

- **Les caractères absents des polices du terminal** (le « ᵉ » de « 4ᵉ », ✘, ⎿, ⧉…) sont dessinés avec les polices de symboles du système au lieu de cases vides.
- **Les sauvegardes et les zips faits dans les fichiers** gardent la date de chaque fichier au lieu du 1er janvier 1980.
- **Un nouveau serveur SSH** se connecte en root sauf si tu changes l'utilisateur : « root » est écrit dans le champ, plus seulement suggéré en gris.
- **Vue git dans une colonne étroite** : les onglets Modifications, Historique, Issues et PR prennent un nom court (le nom complet au survol) au lieu de finir en points de suspension.
- **Une note vide** n'affiche plus l'aide Markdown.

## [0.35.0] - 2026-10-28

### Nouveautés

- **Trois nouveaux jeux** : merci à Jonathan !
  - **Ronnie Run** : un chanteur court sur scène, de plus en plus vite. Saute par-dessus les amplis et les flight cases (Espace ou ↑, maintenu pour sauter plus haut), baisse-toi sous les projecteurs (↓). Ta plus longue course, en mètres, va au classement en ligne.
  - **Riff Hero** : une minute de metal composée à chaque fois, à jouer sur les cordes au bon moment. Seul pour battre ton record, ou en battle contre un autre joueur en ligne : le même morceau au même moment, le plus haut score gagne.
  - **Backstage** : ramasse des médiators dans les coulisses sans te faire attraper par Krog, qui s'énerve tous les dix médiators et appelle ses copains. Espace pose un ampli derrière toi qui les bloque quelques secondes.
  - Comme les autres jeux : une partie par demi-journée de travail, et la page des jeux range ses cartes sur plusieurs lignes quand la fenêtre est étroite.
- **Décompresser un zip** dans les fichiers, en local ou sur un serveur : depuis le menu d'un panneau ou de l'arborescence, dans un dossier à son nom (ou directement quand il ne contient qu'un élément).
- **Claude dans un pane connaît tes serveurs et tes bases** : il peut s'y connecter lui-même (les serveurs avec une clé SSH ; ceux avec un mot de passe passent par toi), lit librement, mais te montre toute modification et attend ton accord avant de la lancer.

### Corrections

- **Revenir sur Terminaux, SSH ou Bases de données** rouvre l'onglet que tu regardais, et plus le dernier de la barre.
- **La taille d'un dossier sur un serveur** se calcule en une seconde, là où il fallait des minutes pour des milliers de dossiers.
- **Zipper dans un dossier protégé en écriture** (le `chattr +i` d'ISPConfig, même pour root) le dit clairement, et une ligne en erreur de la file montre son erreur sur une ligne, en entier au survol.
- **Une partie de Ronnie.io s'arrête** quand plus aucune fenêtre ne l'affiche, comme les autres jeux.

## [0.34.0] - 2026-10-27

### Nouveautés

- **Un démineur dans les jeux** : une grille de 16 × 16 et 40 mines, à déminer le plus vite possible. Le premier clic ouvre toujours une zone ; clic droit pour un drapeau, clic sur un chiffre entouré d'autant de drapeaux pour découvrir ses voisins. Ton record est gardé, et avec un pseudo tu entres au classement en ligne (le plus rapide d'abord). Comme Speed Metal et Puissance 4 : une partie par demi-journée de travail. Merci à Jonathan !
- **Des sous-groupes dans les serveurs SSH et les bases de données** : le menu d'un groupe crée un sous-groupe, et un groupe glissé sur un autre s'y range (décalé d'un cran par niveau).
- **Déplacer plusieurs serveurs ou bases à la fois** : choisis-les avec ⌘ / Ctrl ou ⇧ + clic, puis glisse-les ensemble, ou range-les tous d'un coup avec « Déplacer vers » ou « Nouveau groupe ».
- **Tous les disques d'un serveur** : au survol de sa santé dans la barre d'un pane SSH, chaque disque est listé avec son point de montage, sa place prise, sa taille et son pourcentage (la barre montre toujours le plus plein).
- **Les notifications ont deux vrais boutons** : « Aller à l'onglet » (ou « Voir le mail ») et « Fermer », toujours visibles, au lieu d'une petite flèche qui n'apparaissait qu'au survol.

### Corrections

- **Le mode clair ou sombre du système ne se voit plus dans Ronnie** : avec macOS en mode clair et un thème sombre, des boutons étaient clairs avec un texte clair. Seul le thème choisi compte maintenant.

## [0.33.0] - 2026-10-22

### Nouveautés

- **Sauvegarde automatique de la configuration** : dans le dossier de ton choix (Nextcloud, Dropbox, iCloud Drive, un disque…), chaque jour ou chaque semaine, et aussi à la fermeture de Ronnie si tu veux. Le nombre de sauvegardes gardées se règle (7 par défaut) : au-delà, les plus anciennes sont supprimées. Les mots de passe et les clés SSH peuvent y aller, chiffrés avec un mot de passe de sauvegarde gardé sur l'ordinateur comme les autres. Ronnie le propose une fois au lancement ; tout se règle ensuite dans Réglages > Général > Sauvegarde. Une sauvegarde s'importe comme un export.
- **Les issues git sur GitLab aussi** : un dépôt dont le remote n'est pas sur GitHub lit, crée, commente, ferme et rouvre ses issues avec `glab`, y compris sur un serveur GitLab à soi, avec un message qui dit comment installer `glab` ou s'y connecter.
- **Tester un serveur SSH avant de l'enregistrer** : « Tester la connexion » dans son éditeur se connecte avec ce qui est saisi (même un mot de passe pas encore enregistré, les questions du serveur posées dans la fenêtre) et affiche le système du serveur, ou l'erreur de ssh.
- **Dupliquer une connexion de base de données ou une note** : la copie d'une connexion garde ses réglages et son mot de passe, et se range juste après l'originale ; la copie d'une note se fait dans le même dossier et s'ouvre.

### Corrections

- **Export de la configuration** : les notes qu'il contenait sont bien reprises à l'import, et la mémoire commune Claude en fait maintenant partie.
- **Processus** : la page a un bouton pour la fermer ; les lignes ne bougent plus sous le pointeur (seuls leurs chiffres changent), le bouton d'arrêt ne clignote plus et ne décale plus les lignes, et une ligne cliquée reste sélectionnée.
- **Issues git** : dans une colonne étroite, les boutons Actualiser et Nouvelle ne cachent plus les filtres Ouvertes / Fermées / Toutes.

## [0.32.0] - 2026-10-20

### Nouveautés

- **Les clés PuTTY (.ppk) marchent pour les serveurs SSH** : choisies comme fichier de clé, Ronnie en fait une copie au format OpenSSH, celui que ssh sait lire, sans passer par PuTTYgen. Formats PuTTY 2 et 3, clés RSA, ECDSA et Ed25519. Une clé protégée garde sa passphrase : elle sert une fois à la convertir (enregistrée ou tapée dans l'éditeur du serveur), et ssh la demande ensuite comme d'habitude.
- **Importer les sessions PuTTY** : dans les réglages SSH, les sessions enregistrées dans PuTTY sont ajoutées d'un clic, avec leur adresse, utilisateur, port, clé et rebond par un serveur SSH, rangées dans un groupe « PuTTY ».
- **Des groupes pour les bases de données**, comme pour les serveurs SSH : un nouveau groupe depuis le « + » de la section ou « Déplacer vers » sur une connexion, et les connexions comme les groupes se réordonnent en les faisant glisser.

## [0.31.0] - 2026-10-20

### Nouveautés

- **Une page des processus** de la machine, ouverte d'un clic sur les jauges des ressources dans la colonne de gauche (ou par « Processus et ports » dans leur détail) : CPU, mémoire, disque, durée et ports TCP en écoute de chacun, avec l'onglet de Ronnie où il tourne (un clic y mène). Filtre par nom, PID, port ou commande, tri par colonne, regroupement par nom, et les cases « Les miens », « Avec un port », « Lancés dans Ronnie ». Un processus s'arrête de la page, et se force s'il résiste ; un port s'ouvre dans le navigateur.
- **Claude connaît Ronnie** : une session de Claude Code qui démarre dans un pane apprend ce que Ronnie propose (versions de Node.js, Mails Catcher, serveurs SSH, bases de données) et le suggère au bon moment, plutôt qu'un outil extérieur. Réglage « Présenter Ronnie à Claude », partie Claude.
- **Une mémoire commune des projets pour Claude** : chaque session dans un pane note son projet et ta première demande, et les autres sessions savent ainsi sur quoi d'autre tu travailles, sans le détail. Gardée dans le dossier de Ronnie, sur cette machine, jamais envoyée ni partagée. Coupée par défaut : Ronnie le demande une fois au lancement (si Claude Code est installé), puis réglage « Mémoire commune des projets ».

### Corrections

- Windows : un terminal restauré dont PowerShell ne démarrait jamais (l'ancien contenu affiché, aucun prompt, le clavier sans effet) est relancé tout seul au bout de 10 secondes.
- Mails Catcher : un clic sur un lien ou un bouton d'un mail ouvre bien le navigateur.

## [0.30.0] - 2026-10-17

### Nouveautés

- **Une catégorie Téléchargements** dans la colonne de gauche : des modules facultatifs, des applis à part qu'on installe à la demande et qui s'ouvrent dans leur propre fenêtre. Une carte par module pour le télécharger, l'ouvrir, le mettre à jour, voir ses nouveautés ou le désinstaller. Les modules s'installent dans le dossier de Ronnie (rien ailleurs sur le système) et sont vérifiés par leur SHA-256, comme les mises à jour de Ronnie. Leurs nouvelles versions sont cherchées toutes les heures ; une pastille sur l'icône signale une mise à jour qui attend.
  - Premier module : **Serj**, un lecteur de BD en PDF qui lit **case par case** : chaque case remplit l'écran et la caméra glisse jusqu'à la suivante, avec une bibliothèque des albums et leurs couvertures.
- **Ronnie.io : la pluie acide**. Des abris apparaissent en vert sur le sol et sur la carte, l'acide teinte puis recouvre tout le reste ; une flèche montre l'abri le plus proche, et les 5 dernières secondes s'affichent au milieu de l'écran.

## [0.29.0] - 2026-10-16

### Nouveautés

- **Une catégorie Dev** dans la colonne de gauche, avec ses outils :
  - **Node.js façon nvm** : les versions s'installent dans le dossier de Ronnie (rien sur le système), choisies dans la liste de nodejs.org (LTS ou toutes, avec un filtre) et vérifiées par leur SHA-256. Chaque terminal local choisit sa version (menu « Gérer les versions… », badge vert dans sa barre), gardée dans sa disposition et ses profils, reprise par ses divisions ; une version par défaut pour les nouveaux terminaux. Le shell (zsh, bash, PowerShell) la met en tête du PATH et suit un changement dès la commande suivante.
  - **Mails Catcher** : un serveur SMTP sur 127.0.0.1 (port 1025, modifiable) qui garde tous les mails qu'on lui envoie sans en délivrer aucun. Une notification pour chaque mail reçu (celle de la fenêtre et/ou celle du système), qui mène à lui. Recherche, sélection de plusieurs mails à supprimer ou marquer lus / non lus, et des mails affichés comme dans une messagerie (HTML, liens, images), avec les onglets texte, HTML, en-têtes et source, les pièces jointes à enregistrer et l'ouverture dans le navigateur.
- **Une page des jeux** : l'icône Jeux de la colonne de gauche montre chaque jeu dans une carte (ce qu'il est, son record ou les joueurs en ligne, quand il revient pendant les heures de travail). Un clic l'ouvre, un clic droit dans une nouvelle fenêtre.

### Changements

- Un clic sur l'icône d'une catégorie affiche aussi son écran (son dernier onglet, les notes, la musique, le dernier jeu…), jamais celui d'une autre resté derrière.
- La barre des profils ne s'affiche plus sur l'accueil qu'avec les terminaux, plus avec SSH, les bases de données…
- Les ressources de la machine ne montrent plus que ses vrais disques : plus de .dmg monté, d'ISO ni de volumes système, toujours affichés pleins en rouge.

### Corrections

- Thème Jurassic Park : les fougères passent sous les cartes de la musique et de la mise à jour.

## [0.28.0] - 2026-10-15

### Nouveautés

- **Les terminaux façon VS Code** :
  - **Les profils dans une barre en haut**, rangés par groupe dans des capsules. Chaque profil a la teinte de sa couleur : plein quand il est ouvert, souligné quand il est affiché. Au survol, son dossier et ses panneaux.
  - **On les réordonne par glisser-déposer**, on les fait passer d'un groupe à l'autre, et on déplace les groupes par leur nom. Un clic sur un groupe liste tous ses projets, avec l'interrupteur « Tout afficher » ; un clic droit le renomme ou le supprime.
  - **La barre défile** à la molette, au trackpad ou avec des flèches sur ses bords (qu'on peut masquer dans les réglages).
  - **À gauche, les fichiers du profil affiché**, depuis son dossier, avec la recherche et tout le menu du clic droit. Le dossier se change depuis le menu « … ».
  - **Ou son git** : la branche, les modifications, l'historique et les issues. Le fichier ou le commit choisi s'affiche à droite.
  - **Les fichiers s'ouvrent dans des onglets** à côté des terminaux, avec un point quand ils ne sont pas enregistrés. ⌘ E passe des terminaux au dernier fichier, et inversement.
- **Le glisser-déposer dans les fichiers** montre où l'élément va atterrir : le dossier visé s'éclaire, avec « fichier → dossier » à côté du pointeur. Un dossier fermé s'ouvre si on reste une seconde dessus, la liste défile près de ses bords, et lâcher dans le vide dépose à la racine.
- **Un thème Jurassic Park**, à débloquer en faisant 5000 points dans une partie de Ronnie.io (même avec un record déjà au-dessus) : bandes de sécurité jaunes et noires, logo du parc avec son T-rex, fougères, alarme rouge, et un clin d'œil à Nedry.
- **Un clic sur l'usage de Claude** ouvre claude.ai.

### Changements

- La catégorie « Fichiers » disparaît de la barre latérale : ses fichiers sont maintenant dans celle des terminaux.
- Le bouton git de la barre des panneaux disparaît : git est dans la barre latérale.

### Corrections

- L'usage de Claude affiché ne saute plus quand plusieurs sessions de Claude Code sont ouvertes : une session au repos n'écrase plus les chiffres d'une session active.

## [0.27.1] - 2026-10-12

### Nouveautés

- **Un nouvel écran de démarrage** : deux projecteurs balaient la scène, les lettres de Ronnie s'écrasent une à une dans une gerbe d'étincelles, un éclair se pose sous le nom et « Un terminal métal » se tape au clavier, avant que l'écran ne s'éteigne comme un vieux téléviseur.
- **La visite guidée refaite** pour le Ronnie d'aujourd'hui, en 10 étapes : la colonne des catégories, le panneau, les splits, la barre du panneau, les serveurs SSH et leurs fichiers, les bases de données, Claude Code, les notes, la musique et les jeux. Elle s'affiche une fois après la mise à jour, et se revoit dans les réglages.
- **« Copier vers… »** dans les fichiers, à côté de « Déplacer… ». Comme pour le déplacement, il demande quoi faire des noms déjà présents : remplacer (les dossiers sont fusionnés) ou ignorer, si besoin pour toute la session.
- **Les longues opérations sur les fichiers dans la file des transferts** : supprimer, déplacer, copier ou changer les permissions affiche une ligne avec la progression quand ça dure, qu'on peut arrêter, et la navigation continue pendant ce temps.
- **Copier et supprimer sur un serveur se fait sur le serveur** (avec `cp` et `rm` par SSH), sans que chaque fichier fasse l'aller-retour avec l'ordinateur : beaucoup plus rapide. Par SFTP comme avant quand le compte n'a pas de shell.
- **Les profils et les hôtes ouverts ressortent dans la barre latérale**, même quand rien n'y tourne : leur nom en entier, les fermés estompés.

### Corrections

- Les transferts de nombreux fichiers n'échouent plus avec « handle limit reached ».
- Les suppressions et les changements de permissions sur un serveur vont plus vite, plusieurs fichiers à la fois.
- Les jeux ne sont plus tous bloqués au premier lancement pendant les heures de travail.
- Le badge d'une catégorie compte les onglets où un programme tourne, et non plus les onglets ouverts ; son animation suit sa bordure.

## [0.26.0] - 2026-10-12

### Nouveautés

- **La santé des serveurs SSH** dans la barre de leurs panes : processeur, mémoire et disque le plus plein, relus toutes les 5 s par une connexion discrète (en jaune à partir de 80 %, en rouge à partir de 90 %). Au survol, la charge, le détail et depuis quand le serveur est allumé. Une notification quand un disque dépasse 90 %. Se désactive dans les réglages (« Santé des serveurs SSH »).
- **Le logo GitHub ou GitLab** dans la barre d'un terminal local ouvert dans un dépôt : un clic ouvre la page du dépôt.
- **Les jeux limités pendant les heures de travail** (8 h 30 - 12 h, 14 h - 18 h, jusqu'à 17 h 20 le vendredi) : une partie de Speed Metal et de Puissance 4 par matinée et par après-midi, 10 minutes de Ronnie.io, puis une page qui dit quand ils reviennent.

## [0.25.0] - 2026-10-11

### Nouveautés

- **Les ressources de la machine** en bas de la colonne de gauche, sous les catégories : processeur et carte graphique avec leur dernière minute en courbe, mémoire et disque le plus rempli. Au survol, le détail : chaque disque, l'espace utilisé, ce qui est lu et écrit par seconde. Aussi dans la sidebar repliée ; se désactive dans les réglages (« Ressources de la machine »).
- **Recharger le shell** dans le menu d'un terminal local : un shell neuf, dans le même dossier, sans relancer les commandes de démarrage.

### Corrections

- Ronnie.io : la nuit assombrit bien toute la carte jusqu'aux coins de l'écran.

## [0.24.0] - 2026-10-09

### Nouveautés

- **Ronnie.io bouge plus** : les événements s'enchaînent (le premier au bout de quelques secondes, le suivant peu après la fin du précédent), et parfois **deux en même temps**, affichés l'un sous l'autre.
- **Trois nouveaux événements** sur Ronnie.io :
  - **L'Envers** : le plateau se retourne, le monde rougit, des spores flottent… et un **Démogorgon** rôde. On ne le voit que de près, les lumières grésillent quand il approche ; il traque les plus gros et fait éclater ce qu'il attrape. Il fuit les groupes.
  - **Les portails** : deux paires de trous de ver ; on entre dans l'un, on ressort par son jumeau, lancé. Ils sont aussi sur la mini-carte.
  - **Les virus en folie** : les virus filent dans tous les sens, rebondissent sur les murs et se multiplient.
- **Mode spectateur** sur Ronnie.io : « Regarder », à côté de « Jouer », range la carte pour suivre la partie. ← → passent d'un joueur à l'autre, un clic sur le classement suit ce joueur, C montre toute la carte, Entrée lance une partie, Échap revient.

### Corrections

- Ronnie.io : les bots ne restent plus collés contre les murs quand ils fuient ; ils longent le mur ou se dégagent vers le milieu.

## [0.23.0] - 2026-10-09

### Nouveautés

- **Catégorie « Fichiers »** dans la colonne de gauche : les dossiers de l'ordinateur en arborescence, comme l'explorateur de VS Code.
  - Un **champ de recherche** cherche dans tous les sous-dossiers ; clic droit sur un dossier → « Rechercher dans ce dossier » pour ne chercher que dedans.
  - Double-clic sur un fichier texte : il s'ouvre dans l'éditeur de Ronnie ; un document (Excel, Word, PDF, images…) s'ouvre avec son application.
  - Les mêmes possibilités que les fichiers d'un terminal : glisser-déposer pour déplacer (⌥ pour copier), « Déplacer vers… », dupliquer, compresser, permissions, taille d'un dossier, renommer et créer en place, supprimer. Sélection de plusieurs éléments avec ⌘ clic et Shift clic.
  - Des fichiers glissés depuis le Finder y sont copiés ; des éléments glissés hors de la fenêtre vont dans le Finder ou une autre application.
  - Le dossier de départ se choisit dans le menu ⋯ (un dossier, celui du terminal, le dossier personnel), ou par clic droit → « Partir de ce dossier ». Fichiers cachés à afficher ou non, « Ouvrir un terminal ici ».
  - La colonne s'élargit en tirant sur son bord (double-clic : largeur d'origine).
- **Ouvrir avec** dans les fichiers d'un terminal : le double-clic ouvre un document avec l'application par défaut du système, et le clic droit propose « Ouvrir avec ▸ » avec les applications compatibles, comme dans le Finder, l'Explorateur Windows ou le bureau Linux (« Autre application… » pour en choisir une autre). Un fichier d'un serveur est téléchargé puis ouvert (une copie : les modifications ne repartent pas sur le serveur).
- **Les icônes de la colonne de gauche se réorganisent** en les faisant glisser ; l'ordre est gardé.
- **Sidebar repliée** : seulement les icônes des grandes sections ; au survol, un panneau affiche ce que la sidebar dépliée listerait (un clic le garde ouvert).
- **Les jeux dans une nouvelle fenêtre** : clic droit sur un jeu → « Ouvrir dans une nouvelle fenêtre ». Une fenêtre qui affiche un jeu, les notes ou la musique ne se ferme plus quand son dernier onglet se ferme.
- **Ronnie.io** : cinq nouveaux événements. Le **rush**, où tout le monde va plus vite ; la **nuit**, où l'on ne voit plus qu'autour de soi ; la **pluie de météorites**, qui font éclater ce qui est dessous ; le **roi de la colline**, un cercle où l'on grossit ; le **festin**, où les granules valent trois fois plus.

## [0.22.1] - 2026-10-09

Version pour Windows seulement.

### Corrections

- Sous Windows, Ronnie s'arrêtait au démarrage, sans ouvrir de fenêtre, sur certains PC à carte graphique Intel : leur pilote Vulkan plantait. Ronnie dessine maintenant avec DirectX 12.

## [0.22.0] - 2026-10-08

### Nouveautés

- **Ronnie.io plus coriace** : les bots ont maintenant chacun leur caractère. Le fermier mange ses granules et fuit tôt, le chasseur se divise pour te prendre en visant là où tu vas, l'opportuniste guette tes morceaux quand tu viens de te diviser, le campeur se cache sous les virus. Ils peuvent aussi grossir un peu plus que le plus gros joueur : il y a toujours plus gros que toi.
  - **Prime** : premier depuis une minute, ta tête est mise à prix (une cible dorée sur ta bulle) et les bots te chassent. Tiens une minute de plus et elle tombe.
  - Deux nouveaux **événements** : la **zone** se resserre et ce qui reste dehors fond ; un **trou noir** s'ouvre, attire tout ce qui passe près et avale les petits.
  - Deux nouveaux **bonus** : le **fantôme** traverse les virus, la zone et le trou noir ; la **mine** se pose derrière toi avec E et fait éclater le premier qui passe dessus.
  - Échap met maintenant la partie en **pause**, comme P ; la carte de pause a un bouton « Quitter la partie ».
- **Chat dans les jeux** à plusieurs : à côté de la grille du Puissance 4 en ligne, avec l'autre joueur (il suit dans la revanche) ; en haut à gauche dans Ronnie.io dès que vous êtes au moins deux, Entrée pour écrire.
- **Zoom à la molette** : ⌘ + molette agrandit ou réduit toute l'interface (Ctrl + molette sous Linux et Windows), ⌥ + molette seulement le texte des terminaux (Alt + molette). Le texte des terminaux a aussi ses raccourcis, ⌘ ⌥ + / ⌘ ⌥ − / ⌘ ⌥ 0.
- **Raccourcis du zoom modifiables** dans Réglages → Raccourcis, comme ceux de la molette ; un bouton « Tout réinitialiser » remet tous les raccourcis d'origine.
- Le **numéro de version** s'affiche en bas de la colonne des catégories.

### Corrections

- Les notifications de fin de commande et de Claude arrivent aussi quand la fenêtre de Ronnie est réduite ou cachée.
- Sur macOS, le menu Fenêtre a les entrées du système (déplacer vers un autre écran, remplir, juxtaposer) : de quoi ramener une fenêtre restée sur un écran débranché.

## [0.21.0] - 2026-10-07

### Nouveautés

- **Prévenu quand Claude a fini** : quand Claude Code termine sa tâche ou attend ta réponse dans un pane qui n'est pas à l'écran (autre onglet, jeu, notes, Ronnie au second plan), tu reçois une notification, et l'onglet a un ✓. Ronnie ajoute pour ça des hooks à Claude Code, à côté des tiens ; l'option est dans Réglages → Claude Code.
- **Pause dans Ronnie.io** : quitter la page du jeu en pleine partie la met en pause (ou P). Ta bulle est protégée : elle ne bouge plus, ne mange rien et personne ne peut la manger. Elle t'attend 30 minutes, connecté ou non : reviens et clique sur « Reprendre ». Au-delà, tu sors de la partie et ta masse compte au classement.

### Corrections

- Les **notifications système** s'affichent enfin sur Windows (fin d'une commande longue, bouton « Tester »).
- Sur macOS, la notification système s'affiche aussi quand Ronnie est au premier plan (bouton « Tester », commande finie dans un autre onglet).

## [0.20.1] - 2026-10-06

### Corrections

- Ronnie.io restait bloqué sur « Connexion au serveur de jeux… » : la connexion sécurisée au serveur échouait. Si elle échoue encore, la page le dit au lieu d'attendre.

## [0.20.0] - 2026-10-06

### Nouveautés

- **Ronnie.io**, un nouveau jeu dans la catégorie Jeux, comme agar.io : tout le monde joue dans le même monde, qui tourne sur le serveur de jeux. La souris dirige ta cellule, Espace la divise pour attraper les autres, W éjecte de la masse. Mange les granules et les plus petits que toi, fuis les plus gros, et méfie-toi des virus verts.
  - Des bots complètent la partie quand il y a peu de joueurs ; ils ont un badge « BOT » dans le classement.
  - Des **bonus** traînent sur la carte : vitesse, aimant à granules, bouclier.
  - Des **événements** passent : une pluie de granules dorées, et un Boss géant à abattre. Et parfois, **Ronnie** apparaît, tout rose : qui le mange gagne son skin.
  - Des **skins** à débloquer en jouant : une partie, 5, 10, 25 parties, 25 joueurs mangés, 1 000 puis 3 000 de masse en une partie.
  - Le classement de la partie en direct, le fil des joueurs mangés, et le classement des records (la plus grosse masse de chaque joueur).
  - Invite un joueur en ligne à te rejoindre depuis la carte du jeu.
- **Puissance 4**, dans la catégorie Jeux : contre l'ordinateur (facile, moyen, difficile), ou contre un autre joueur en ligne, avec invitations, revanche et classement des victoires.
- **Ton pseudo**, en bas de la catégorie Jeux : il est demandé la première fois, il est unique, et il sert pour les classements en ligne et pour jouer contre les autres.

### Changements

- Les listes de titres aimés et de genres de la radio sont plus hautes dans leur fenêtre.

## [0.19.0] - 2026-10-06

### Nouveautés

- **Nouvelle barre latérale** : une colonne d'icônes à gauche (Local, SSH, Bases, Musique, Notes, Jeux) choisit ce que la barre affiche à côté. Elle suit ce qui est à l'écran (un onglet SSH montre la catégorie SSH), et un clic sur l'icône déjà choisie replie la barre. Le nombre d'onglets ouverts et la fin d'une longue commande s'affichent sur les icônes.
  - La catégorie **Musique** donne les rubriques de la bibliothèque et la radio. La carte de la radio ne s'affiche plus que pendant la lecture.
  - La catégorie **Jeux** ouvre Speed Metal, avec le meilleur score.
  - Les catégories se masquent dans Réglages › Général.
- **Ctrl+C / Ctrl+V pour copier et coller** sous Windows et Linux, en option (Réglages › Raccourcis) : sans sélection, Ctrl+C interrompt toujours le programme.
- **Speed Metal** : 200 nouveaux mots, en français et en anglais.

### Changements

- Seules les parties jouées dans le jeu partent au classement mondial, plus les scores gardés dans les réglages. Une partie que le serveur n'a pas reçue est renvoyée plus tard.
- L'icône « Revenir au terminal » de la vue Git s'affichait en carré : elle est redessinée.

## [0.18.0] - 2026-10-06

### Nouveautés

- **Notes**, dans une section de la barre latérale, en Markdown. Le « + » crée une note ou un dossier, et un dossier peut avoir des sous-dossiers. Les notes s'affichent à la place des terminaux (⌘ ⇧ N sur macOS, Ctrl+Alt+N ailleurs), classées par date, avec les épinglées en tête et une recherche.
  - Chaque note s'affiche rendue ou en Markdown. Un double-clic sur le rendu passe au Markdown, à la ligne cliquée.
  - Une barre de mise en forme propose titres, listes, tâches, gras, italique, barré, code, liens, citations, séparateurs et tableaux. Dans un tableau, ⇥ passe à la cellule suivante.
  - Images et pièces jointes, collées ou glissées dans la note.
  - Les notes supprimées restent 30 jours dans « Suppressions récentes ».
- **Procédures stockées, fonctions et déclencheurs** (MySQL, MariaDB et SQL Server), dans deux nouveaux onglets de la base et sous chaque table. On peut les créer, modifier, dupliquer, supprimer et exécuter (une fenêtre demande les paramètres), et activer ou désactiver un déclencheur.
  - Ils se modifient dans un formulaire à la phpMyAdmin (paramètres, type renvoyé, options, définition), avec le SQL généré sous les yeux, ou directement en SQL.
  - L'enregistrement est sûr : le nouveau code est d'abord essayé sur une copie, et si le serveur le refuse, l'ancienne version reste en place.
- **Glisser ou coller des fichiers dans un terminal SSH** : ils sont envoyés sur le serveur, dans le dossier courant, et leur chemin est tapé. Une image collée pour Claude Code part dans /tmp sur le serveur, comme en local.
- **Glisser des fichiers sur un terminal local** tape leurs chemins, échappés, au curseur (Claude Code joint les images).
- **Coller une image pour Claude Code** marche aussi au clavier et depuis le menu (Alt+V sous Windows).
- **Première connexion à un serveur SSH** : l'empreinte du serveur est demandée dans une fenêtre, au lieu de la question de ssh dans le terminal.
- **Renommer les commandes enregistrées** du terminal : le nom s'affiche à la place de la commande.
- **Temps restant estimé** dans les transferts du gestionnaire de fichiers, et la durée totale une fois fini.
- **Le dossier dans la barre d'un pane** se modifie d'un clic, et Entrée y va avec `cd`, même sur un serveur. Le menu du terminal propose aussi « Copier le chemin ».
- **Lignes orphelines** : depuis le menu d'une table, une requête liste les lignes dont la clé étrangère ne pointe sur rien.
- **Import de base de données** :
  - Les `.zip` contenant un `.sql` sont acceptés.
  - Après une erreur de clé étrangère, un bouton relance l'import sans les vérifier.
  - Les options d'export et d'import sont expliquées dans une fenêtre.

### Changements

- Après `cd `, seuls les dossiers sont proposés, et dès que rien n'est encore tapé (aussi `pushd`, `Set-Location`…).
- « Connexion refusée » sur une base en connexion directe suggère de passer par un tunnel SSH.
- Une base à travers un tunnel SSH prend 127.0.0.1 comme hôte, et une URL collée dans l'hôte est nettoyée.
- Les longs `INSERT` d'un import sont découpés quand ils dépassent la taille permise par le serveur.
- Si on la décoche, la vérification des clés étrangères reste coupée pendant tout l'import. L'export ne la force plus.
- La fenêtre de suppression de tables a la case des clés étrangères.
- L'affichage de la base est relu après une modification qui a échoué en partie, ou une modification tapée dans l'éditeur SQL.
- Les messages d'erreur en haut de la fenêtre se ferment (✕) et disparaissent tout seuls après 12 secondes.
- Les icônes de crayon qui s'affichaient en carré sont redessinées.

## [0.17.0] - 2026-10-02

### Nouveautés

- **Musique**, depuis ton propre serveur Subsonic (Navidrome, Gonic, Airsonic, Ampache…), réglé dans Paramètres › Musique avec un test de connexion. Le mot de passe est chiffré sur l'ordinateur, et seul un jeton salé part vers le serveur.
  - **La bibliothèque**, avec les pochettes, ouverte par « ♫ Musique » en bas de la barre latérale. L'accueil montre les albums ajoutés récemment, écoutés récemment, les plus écoutés et au hasard. On y trouve aussi tous les albums (avec 7 tris et un défilement infini), les artistes, les playlists, les coups de cœur et la recherche (⌘ F). Un album, un artiste ou une playlist s'ouvre dans la page et se joue à partir de n'importe quel morceau, dans l'ordre ou au hasard.
  - **La radio** : des morceaux au hasard, d'un genre ou de tous, ou de tes coups de cœur.
  - **Le lecteur**, en bas de la barre latérale : pochette, titre et artiste (un clic ouvre l'album), ♥, précédent, pause, suivant, barre de progression à cliquer ou à glisser, volume à la molette.
  - **J'aime** sur un morceau ou un album, retrouvé dans les coups de cœur et partagé avec les autres applis du serveur. Les écoutes lui sont envoyées aussi.
  - **Les touches multimédia** ⏯ ⏭ ⏮, même quand Ronnie est en arrière-plan, et le morceau affiché dans le Centre de contrôle (macOS) ou les contrôles multimédia (Windows).
  - La lecture démarre dès les premières secondes reçues. Les formats qui ne se lisent pas progressivement (M4A, Opus…) sont convertis en MP3 par le serveur.
- **Classement mondial** du Speed Metal : la meilleure partie de chaque joueur, sous son pseudo. Sans connexion, ce sont tes propres parties qui s'affichent, et elles sont envoyées une fois en ligne.
- **Dicter à Claude** a son raccourci (⌥ Espace sur macOS, Ctrl+Maj+Espace ailleurs). Appuyé, il écoute jusqu'à « stop micro » ; maintenu, tant qu'on le tient. En fin de phrase : « nouvelle ligne », « annule », « Échap ».

### Changements

- La musique se met en pause pendant une partie de Speed Metal et reprend après.
- « Vérifier maintenant » disparaît pendant qu'une mise à jour s'installe.

## [0.16.0] - 2026-10-02

### Nouveautés

- **Visite guidée** au premier lancement : le tour des fonctionnalités principales en 7 étapes, chacune avec un schéma de la fenêtre où la partie présentée s'éclaire. « Passer » la ferme, et Paramètres › Général › Visite guidée › Revoir la relance.
- **Dicter à Claude** (macOS et Windows) : un micro apparaît dans la barre d'un pane où Claude Code tourne. On parle, et le message part tout seul quand on s'arrête. Sous Windows, il faut activer « Reconnaissance vocale en ligne ».
- **Exporter et importer la configuration** dans un `.zip` (Paramètres › Général › Sauvegarde) : réglages, hôtes SSH, bases de données, profils, onglets, historiques et contenu des terminaux. Les mots de passe et les clés SSH peuvent y être inclus, chiffrés avec un mot de passe choisi à l'export. L'import remplace tout, met l'ancienne configuration de côté, et marche aussi d'un système à l'autre.
- Speed Metal :
  - **Partager son score** à la fin d'une partie : une carte aux couleurs du thème, avec son pseudo (retenu pour la fois suivante), à copier en image ou en texte et à coller dans une discussion.
  - **5 mots sans faute font gagner 2 secondes**. La durée de la partie s'affiche avec le score.
- **Un thème secret** se débloque au Speed Metal. Des indices sont cachés dans les astuces de la page d'accueil.
- Une commande qui échoue fait **flasher le bord de son pane** dans la couleur du thème.

### Changements

- Les fenêtres flottantes se ferment d'un clic à côté : la recherche, le menu des commandes enregistrées ⚡ et les suggestions de chemin.
- Thème Ronnie un peu éclairci, pour mieux lire.
- Les mises à jour sont cherchées toutes les 10 minutes, au lieu de toutes les 6 heures.
- Speed Metal : Entrée ne lance plus de partie, pour ne pas relancer sans le vouloir en finissant de taper.

### Corrections

- Barre latérale : « Base locale détectée » passe sur deux lignes au lieu d'être coupée quand la barre est étroite.

## [0.15.0] - 2026-10-02

### Nouveautés

- **Placer les panneaux où on veut** en les glissant par leur barre : au centre d'un autre panneau ils échangent leur place, près d'un de ses bords le panneau glissé se met de ce côté, tout au bord de l'onglet il prend toute la largeur ou la hauteur. La zone visée s'éclaire pendant le glisser.
- Gestionnaire de fichiers :
  - **Déplacer…** au clic droit sur un fichier ou un dossier : une fenêtre pour choisir la destination en naviguant dans les dossiers (ou en tapant son chemin), en local comme en SSH.
  - Les éléments déplacés ou transférés restent **en surbrillance** dans le dossier où ils arrivent.
  - **Glisser des fichiers hors de la fenêtre**, vers le Finder, l'Explorateur ou un gestionnaire de fichiers Linux ; les fichiers d'un serveur sont téléchargés là où on les dépose.
- Éditeur de fichiers : une **barre de raccourcis** en bas, façon nano, et de nouveaux raccourcis : ⌃ K couper la ligne et ⌃ U la recoller, ⌥ ↑ / ⌥ ↓ déplacer la ligne, ⌥ ⇧ ↑ / ⌥ ⇧ ↓ la dupliquer, ⌘ ⌥ F rechercher et remplacer.
- Vue git d'un **dossier contenant plusieurs dépôts** : chaque dépôt avec sa branche et ses fichiers modifiés, l'un sous l'autre, repliables ; un dépôt s'ouvre seul (historique, branches) et « ‹ dossier » en haut ramène à la liste.
- Bases de données :
  - **Cocher plusieurs tables** d'une base pour les supprimer ou les vider d'un coup.
  - **Export compressé** en `.sql.gz` (case « Compresser », cochée par défaut).

### Changements

- Usage de Claude dans la barre d'un pane : affiché seulement une fois l'usage récupéré, et plus cliquable (le détail reste au survol).

### Corrections

- Terminal : sélectionner du texte en glissant près du haut ou du bas fait défiler, pour sélectionner plus qu'un écran.
- Terminal : « Copier » au clic droit et ⌘ C copient la sélection faite dans un programme qui gère la souris lui-même, comme Claude Code.

## [0.14.0] - 2026-10-01

### Nouveautés

- **SQL Server** dans la partie bases de données, à côté de MariaDB et MySQL : choisir « SQL Server » dans l'éditeur de connexion (port 1433 par défaut).
  - Instances nommées (`serveur\INSTANCE`) : avec le port 1433, son port est demandé au service SQL Server Browser, sinon le port indiqué est utilisé. À travers un hôte SSH comme pour MySQL.
  - Option « Faire confiance au certificat du serveur » pour les certificats auto-signés (le cas par défaut de SQL Server), proposée par le message d'erreur quand il le faut.
  - Tables en `schéma.table`, avec lignes, taille et description ; structure (colonnes, clés, index, `CREATE TABLE` reconstruit) ; contenu paginé, triable et cherchable ; cellules, ajout et suppression de lignes ; création, renommage, vidage et suppression de tables ; ajout, modification et suppression de colonnes.
  - Page SQL avec ses onglets, son historique et l'autocomplétion (noms entre crochets) ; les lignes `GO` séparent les lots comme dans SSMS ; ■ Stop arrête une requête sans couper la connexion.
  - Export d'une table en CSV et exécution d'un script `.sql`, même enregistré en UTF-16 par SSMS.
- **Usage de Claude** dans la barre d'un pane où Claude Code tourne : session de 5 h et semaine (`5 h 24 % · 7 j 41 %`), en jaune à partir de 80 %, en rouge à partir de 95 %, avec l'heure de remise à zéro au survol. Pour les forfaits Pro et Max : Ronnie devient la commande de barre de statut de Claude Code, d'office au lancement ; celle que tu avais continue de s'afficher. Réglages › Général › Claude Code pour la retirer ou masquer l'usage.

### Changements

- Une page d'accueil au premier lancement, et quand aucun onglet n'était ouvert, au lieu d'un nouveau terminal.

### Corrections

- Une fenêtre enregistrée sur un écran débranché depuis s'ouvre sur un écran visible (macOS, Windows).
- Fermer un onglet en arrière-plan n'affiche plus la page d'accueil.
- Visionneuse de fichiers : plus de plantage en sautant (barre de défilement) avant la partie lue.
- Historique SQL : les mots de passe sont masqués sous toutes leurs formes (`IDENTIFIED WITH … BY`, `SET PASSWORD`, `PASSWORD()`, guillemets doubles).
- Gestionnaire de fichiers : un dossier ne peut plus être copié dans l'un de ses sous-dossiers.
- Après une mise à jour, une relance ratée enregistre de nouveau au lieu de rester en lecture seule ; lancé comme service systemd, le redémarrage après une mise à jour se fait.
- Renommer un profil avec un nom vide affiche son propre message.
- Linux (Deepin) : l'icône de Ronnie dans le dock.

## [0.13.0] - 2026-09-30

### Nouveautés

- **Autocomplétion SQL** dans la vue base de données (page SQL et requête au-dessus d'une table) : noms des tables après `FROM`, `JOIN`, `UPDATE`…, colonnes des tables de la requête avec leur type (alias compris : `u.` après `FROM users u`), mots-clés et fonctions MySQL / MariaDB. Tab complète, ↑ ↓ puis Entrée choisit, Échap ferme, ⌃ Espace ouvre la liste.
- **Windows : PowerShell** (7 s'il est installé, sinon celui du système) remplace cmd.exe, avec l'intégration de Ronnie : historique propre à chaque terminal, dossier courant suivi (split dans le même dossier, vue fichiers qui suit le terminal), suggestions de chemins, fin des longues commandes signalée.
- **Nouvelle page d'accueil**, affichée au lancement et quand on ferme l'onglet affiché : bonjour, nouveau terminal / hôte SSH / base de données en un clic, les onglets ouverts pour y revenir, et les profils, serveurs SSH et bases de données en cartes. Le jeu Speed Metal se cache désormais derrière trois clics sur le logo.
- **Onglets de requêtes** dans la page SQL d'une base : plusieurs requêtes côte à côte, chacune avec son résultat, pour comparer sans effacer la précédente. Le résultat d'une requête revient à son onglet même si on en a changé entre-temps, et la requête au-dessus d'une table garde son propre résultat.
- **Champ SQL au-dessus d'une table** : il montre la requête qui a lu les lignes affichées (tri, recherche et page compris), à modifier puis relancer. Il est plus haut, sur plusieurs lignes : ⌘ ↩ exécute, et l'autocomplétion est la même que dans la page SQL.
- **Réglages de l'accueil** (Réglages › Général) : écran de démarrage, astuces, cartes des serveurs SSH et des bases de données, chacun désactivable.
- **« Ne plus me le demander »** dans l'avertissement avant de fermer un onglet ou un pane où un programme tourne encore. Le réglage « Confirmer la fermeture d'un onglet actif » le réactive. Quitter Ronnie demande toujours.

### Corrections

- Linux (AppImage) : les fenêtres de Ronnie prenaient l'icône d'une autre application dans le dock. Elles portent maintenant l'identifiant « ronnie », et l'AppImage installe son entrée de menu et son icône dans `~/.local/share` quand rien ne l'a intégré (AppImageLauncher, Gear Lever…).
- Au lancement, les éléments de la barre latérale qui n'étaient pas ouverts apparaissaient surlignés comme l'onglet actif.
- Windows : Ronnie sait quel programme tourne dans un pane (avertissement avant de le fermer, badge).
- Windows : les questions de ssh sans terminal (vue fichiers SFTP, tunnels de la vue base de données) — mot de passe non enregistré, nouvelle clé d'hôte — s'affichent dans la fenêtre au lieu de faire échouer la connexion, et dans un terminal SSH elles se posent dans le terminal.
- Windows : le mot de passe enregistré n'est donné qu'à un ssh lancé par Ronnie, vérifié par la fenêtre comme sur macOS et Linux.

## [0.12.0] - 2026-09-30

### Nouveautés

- **Page d'accueil** : fermer un onglet (profil, connexion SSH…) ne bascule plus sur un autre onglet pris au hasard. Ronnie affiche sa page d'accueil, qu'on retrouve aussi en cliquant sur le logo, avec des astuces qui défilent. Et une petite surprise pour patienter.
- **Glisser-déposer depuis le Finder** (ou l'Explorateur) dans la vue fichiers : sur un dossier ou dans le panneau, les fichiers sont copiés en local ou envoyés sur le serveur ; un nom déjà pris propose Remplacer ou Ignorer.
- **Écrans de chargement** : connexion SSH d'un terminal, SFTP, base de données, lecture d'un dépôt git, d'un diff ou des issues ont chacun leur écran d'attente animé.

### Changements

- La barre latérale se replie et se déplie en glissant.
- Écran de démarrage : « Fait avec ❤ par Jellfedora ».

### Corrections

- Gestionnaire de fichiers : « Connexion au serveur en cours… » s'affiche pendant la connexion SFTP, au lieu de « Pas connecté au serveur ».

## [0.11.0] - 2026-09-29

### Nouveautés

- **Vue git plus complète** :
  - onglet **Historique** : les commits de la branche (branches et tags en pastilles, auteur, date), avec une recherche ; un commit ouvert montre son message et ses fichiers, chacun comparé côte à côte avec la version d'avant ;
  - **changer de branche** depuis le nom de la branche en haut de la vue : branches locales et distantes filtrables, création d'une nouvelle branche ;
  - commits à pousser et à récupérer (↑ ↓) et bouton **fetch** ;
  - onglet **Issues** GitHub (via le CLI `gh`) : liste ouvertes / fermées / toutes avec recherche, une issue avec ses commentaires, **créer une issue**, commenter, fermer ou rouvrir.
- **Ouvrir dans une nouvelle fenêtre** (clic droit sur le bouton git ou 📁 d'un panneau) : la vue git ou le gestionnaire de fichiers dans une fenêtre à part, sans restreindre la taille du panneau.
- Paramètres > **Fonctionnalités** : tout ce que Ronnie sait faire, regroupé par thème.

### Changements

- Menu du clic droit d'un terminal réorganisé : copier-coller, divisions, dossier, commandes, puis le panneau lui-même.

### Corrections

- Fermer un panneau termine tout ce qui y tournait (programme au premier plan comme tâches en arrière-plan), comme la fermeture d'une fenêtre de terminal ; en quittant Ronnie, ce qui n'est pas encore arrêté l'est aussi.

## [0.10.0] - 2026-09-29

### Nouveautés

- **Vue git d'un pane** : dans un dossier suivi par git, un bouton de branche dans la barre du pane affiche, à la place du terminal, les **fichiers modifiés** (M, A, D, R, U) et, pour celui choisi, sa version du dernier commit et sa version actuelle **côte à côte**, colorées, les changements en rouge et vert. Défilement horizontal, séparateurs à glisser pour régler les largeurs, **mini-carte** du fichier façon VS Code (cliquer ou glisser pour s'y rendre), ↑ ↓ d'une modification à l'autre. En lecture seule.
- **Commandes au démarrage d'un pane** (clic droit ou ⚙ > Commandes au démarrage…) : une commande par ligne (`cd ~/projet`, `nvm use 20`, `npm run dev`…), tapées quand le terminal s'ouvre, une fois son invite affichée. Le bouton ▶ **relance** le terminal et les tape à nouveau. Enregistrées avec la session et les profils.
- **Bouton ⚙ sur chaque pane** : le menu du clic droit, sans avoir à y penser.
- **Rouvrir un terminal fermé** : un pane renommé (ou avec des commandes au démarrage) qu'on ferme reste disponible dans le menu du pane > Rouvrir un terminal fermé, avec son dossier, son historique, ce qu'il affichait et ses commandes.
- Bases de données :
  - Chaque modification faite via l'interface (cellule, ligne, colonne, table, compte…) **montre la requête SQL** qu'elle va exécuter, à valider ; Annuler revient au formulaire. Désactivable dans Réglages > Général.
  - **Coloration syntaxique** du SQL (éditeur, champ au-dessus des tables, confirmations) et bouton **Formater** (⌘ ⇧ F) : une clause par ligne, mots-clés en majuscules.
  - **Historique** complet : les requêtes tapées et les modifications faites via l'interface, avec la date, la base, la durée et le résultat (ou l'erreur) ; recherche, rechargement d'un clic, « Vider l'historique ». Les mots de passe des comptes n'y sont pas écrits.
- Réglages > **Journal** : ce que Ronnie a noté (démarrages, relances, erreurs), avec les dates, à copier pour un rapport de bug ou à vider.

### Corrections

- Linux (Debian…) avec bash : le terminal local charge `~/.bashrc` comme le terminal du système (invite colorée, `ls` en couleur, alias), l'**autocomplétion des chemins** fonctionne, chaque terminal garde son historique et les fins de longues commandes sont notifiées.
- SSH avec un fichier de clé : le mot de passe enregistré sert aussi de **passphrase** de la clé, dans le terminal comme dans la vue fichiers (elle était redemandée à chaque connexion).
- Redémarrage après une mise à jour : la nouvelle version n'est lancée qu'une fois l'ancienne fermée, et le bouton ferme bien toute l'application même cliqué depuis une autre fenêtre. Chaque étape est notée dans le journal.

## [0.9.1] - 2026-09-28

### Changements

- **Mises à jour plus rapides** : sur Mac, un seul téléchargement pour Apple Silicon, deux fois plus léger que l'ancienne app universelle ; la progression s'affiche (pourcentage et Mo reçus) pendant le téléchargement.
- Fichiers publiés : **macOS Apple Silicon**, **Linux en AppImage** et **Windows**. Les Mac Intel et l'archive Linux `.tar.gz` ne sont plus fournis (une installation Linux faite avec l'archive ne se met plus à jour d'elle-même : passer à l'AppImage).

- Gestionnaire de fichiers : une ligne **« .. »** en haut de la liste mène au dossier parent (double-clic) ; on peut y **déposer** des fichiers et dossiers pour les remonter d'un niveau (ou les y transférer depuis l'autre panneau).

### Corrections

- Barre latérale : le texte « Base locale détectée » ne passe plus sous le bouton Ajouter.

## [0.9.0] - 2026-09-28

### Nouveautés

- **Bases de données MariaDB / MySQL**, façon phpMyAdmin : une section « Bases de données » dans la barre latérale (la base locale est détectée et proposée), des connexions comme dans un client lourd (adresse, port, utilisateur, mot de passe chiffré), ou **à travers un hôte SSH** (tunnel ouvert par Ronnie, pour les serveurs qui n'écoutent que sur leur machine).
  - Bases et tables à gauche ; pour une table : **Contenu** paginé et triable, **recherche** dans toutes les colonnes, **champ SQL** au-dessus du tableau, **double-clic pour modifier une cellule** (fenêtre pour les valeurs longues), mettre à NULL, **cases à cocher** pour supprimer des lignes, **insérer une ligne**.
  - **Structure** : modifier le type, le nom, la valeur par défaut, le commentaire d'une colonne (sans perdre sa collation), en ajouter, en supprimer ; index et CREATE TABLE.
  - **Nouvelle table** (formulaire de colonnes), renommer, vider, supprimer une table ; créer, supprimer une base.
  - **Export** d'une base ou d'une table en .sql (ou .sql.gz) cohérent, avec vues, procédures, fonctions, triggers et événements ; **export CSV** d'une table ou d'un résultat ; **import** de .sql / .sql.gz lu au fil de l'eau, même très gros. Option « Vérifier les clés étrangères », cochée par défaut.
  - Page **SQL** avec historique des requêtes ; **bouton Arrêter** pour une requête trop longue, un export ou un import ; reconnexion automatique.
  - **Utilisateurs** : liste des comptes et de leurs droits, créer un compte, changer son mot de passe, accorder ou retirer des droits, supprimer.
  - Le garde-fou demande confirmation avant un DROP, un TRUNCATE, un DELETE ou un UPDATE sans WHERE, un ALTER TABLE … DROP (aussi dans le terminal).
- **Barre latérale repliable** (⌘ B, ou le bouton « en haut) : une colonne de badges avec le R de Ronnie, les icônes des sections, tous les terminaux, profils, serveurs et bases, leurs menus et leurs « + ». Les **sections** Local, SSH et Bases se replient aussi, dans les deux modes.
- **Menu Fenêtre > Nouvelle fenêtre** sur macOS ; au relancement, **toutes les fenêtres** ouvertes sont restaurées.
- Gestionnaire de fichiers :
  - **Déplacer par glisser-déposer** des fichiers et dossiers dans un dossier du même panneau, en local comme en SSH ; un élément du même nom : **Remplacer** (les dossiers sont fusionnés) ou **Ignorer**, avec « Toujours faire ce choix pendant cette session » (aussi pour les transferts).
  - **Sélection au lasso** : glisser depuis la zone vide à côté des noms.
  - **Taille d'un dossier** : clic droit > Calculer la taille.
- Écran de démarrage : un rappel que Ronnie est en **version alpha**, à ne pas utiliser pour des opérations de production.

### Corrections

- Seule la dernière adresse locale ouverte par un terminal est proposée en raccourci (plus toute la liste des ports).

## [0.8.0] - 2026-09-28

### Nouveautés

- **Paramètres entièrement redessinés** : navigation à gauche (Général, Apparence, Raccourcis, Profils, SSH, Configuration, Informations), un titre et une explication par page, les réglages groupés en cartes avec un nom court, une description et des interrupteurs. Nouvelle page **Apparence** (taille de l'interface et du texte, thèmes). Pages SSH et Profils revues : badges, une carte par groupe, méthode de connexion affichée, nom d'un profil modifiable sur place.
- **Barre latérale plus soignée** : badges à l'initiale colorée (ronds pour les serveurs SSH, avec un point vert quand ils sont connectés), élément ouvert mis en valeur, en-têtes de section et nombre d'éléments par groupe.
- **Notifications dans la fenêtre** : quand une longue commande se termine dans un autre onglet alors que Ronnie est au premier plan, un avis aux couleurs du thème s'affiche (un clic mène à l'onglet). Réglages : dans Ronnie, notification du système ou les deux ; emplacement (six positions) ; bouton pour tester.
- **Renommer un panneau** : double-clic sur sa barre, ou clic droit > Renommer le panneau. Le nom s'affiche devant le dossier et se garde dans la session et les profils.
- **Croix pour fermer un panneau**, dans sa barre (avec avertissement si un programme tourne).
- Suggestions de chemins dans le terminal : **↑ ↓** pour choisir, **Entrée** pour prendre celle choisie, **Échap** pour fermer la liste.

### Corrections

- Le ✓ / ✗ de fin de commande s'affiche aussi sur les profils et les hôtes SSH de la barre latérale (seuls les terminaux simples l'avaient).
- La page Profils vide n'affiche plus le message de la section SSH.

## [0.7.1] - 2026-09-28

### Nouveautés

- **Glisser-déposer des panneaux** : dans un onglet divisé, attrape la barre en haut d'un terminal et lâche-la sur un autre : ils échangent leur place, programmes en cours compris. Le panneau survolé s'illumine (⇄). La barre s'affiche désormais sur tous les panneaux d'un onglet divisé, même quand l'affichage du dossier est désactivé.

### Corrections

- « Gérer les commandes… » (clic droit > ⚡ Commandes) ouvre bien la liste des commandes.
- « contenu restauré » ne s'affiche plus au-dessus d'un terminal où il n'y avait rien, et ne s'empile plus au fil des redémarrages.

## [0.7.0] - 2026-09-28

### Nouveautés

- **Plusieurs fenêtres** : clic droit sur un profil ou un hôte SSH > Ouvrir dans une nouvelle fenêtre, clic droit sur un onglet > Déplacer dans une nouvelle fenêtre (sans couper ce qui tourne), ou **⌘ N**. Chaque fenêtre a ses onglets ; un profil déjà ouvert ailleurs y ramène au lieu d'être dupliqué. Les fenêtres se rouvrent à leur place au lancement suivant.
- **Le contenu des terminaux revient** à la réouverture de Ronnie, couleurs comprises (les 5000 dernières lignes, en local comme en SSH), marqué « contenu restauré ». Désactivable dans Paramètres > Affichage.
- **Garde-fou métal** : avant qu'Entrée lance une commande destructrice, Ronnie demande « Tu es sûr, guerrier ? » en expliquant ce qu'elle va faire. `rm -rf` sur `/`, `~` ou un dossier système, `chmod -R` / `chown -R` au même endroit, formatage ou écrasement de disque, fork bomb, `DROP DATABASE`, `DELETE` sans `WHERE`, `TRUNCATE`, volumes Docker supprimés, `git push --force` sur main / master, et sur un serveur `reboot` / `shutdown`. Désactivable dans Paramètres > Affichage.
- **Autocomplétion des chemins** :
  - dans le terminal, en local (zsh) comme sur un serveur SSH : les fichiers et dossiers qui complètent le chemin tapé s'affichent sous le curseur, **→** complète, **⌥ ↑ ↓** choisit. Sur un serveur, la ligne est lue après l'invite habituelle et les fichiers viennent par SFTP (hôtes qui se connectent sans rien demander) ;
  - dans la barre de chemin du gestionnaire de fichiers (local et serveur) : Tab complète, ↑ ↓ choisit.
- **Permissions en local** aussi, dans la même fenêtre qu'en SFTP, avec les bits spéciaux (setuid, setgid, sticky), une valeur octale ou textuelle (`u+x`, `go-w`, `rwxr-xr-x`), des cases mixtes quand plusieurs éléments diffèrent (chacun garde son bit), et en récursif : tout, fichiers seulement ou dossiers seulement.
- **SSH : option Couleurs** par hôte, pour les serveurs qui ne colorent rien : invite colorée (rouge pour root), `ls`, `grep` et `diff` en couleur, la configuration du serveur étant chargée d'abord (bash).

### Corrections

- Cliquer un onglet, un profil ou un hôte SSH donne aussitôt le clavier au terminal.
- Le lien « Nouveautés » des mises à jour s'ouvre bien.
- Icônes plus grandes en haut à droite des terminaux.

## [0.6.0] - 2026-09-28

### Nouveautés

- **Éditeur de fichiers intégré** au gestionnaire de fichiers : clic droit > Modifier, Entrée, ou double-clic sur un fichier local. Le fichier s'ouvre à la place des panneaux, sans logiciel externe.
  - Numéros de ligne, coloration pour une trentaine de formats (YAML, JSON, `.env`, nginx, Dockerfile, shell, PHP, JS/TS, Python, HTML, CSS, SQL…).
  - **⌘ S** enregistre directement sur le serveur : le fichier garde son propriétaire et ses permissions. S'il a été modifié ailleurs depuis son ouverture, Ronnie propose d'écraser ou de recharger.
  - Rechercher (⌘ F, ⌘ G / ⇧ ⌘ G, respect de la casse), remplacer et tout remplacer, aller à la ligne (⌘ L).
  - Indentation détectée (tabulations, 2 ou 4 espaces), Tab / ⇧ Tab sur la sélection, Entrée garde l'indentation, ⌘ / commente les lignes.
  - Fins de ligne CRLF et BOM conservés ; « Enregistrer les modifications ? » avant de fermer.
- **Gros fichiers** :
  - de 1 à 200 Mo, un moteur d'édition qui ne dessine que les lignes visibles : frappe, défilement et recherche restent fluides, même sur des millions de lignes ;
  - au-delà, une **visionneuse en lecture seule** de taille illimitée qui lit le fichier par morceaux, cherche dans tout le fichier et peut **suivre** ce qui s'ajoute à la fin, comme `tail -f` (aussi par clic droit > Afficher en lecture seule).
- **Fichiers des terminaux locaux** : ⌘ E, 📁 dans l'en-tête ou clic droit > Fichiers de ce dossier ouvre le dossier courant du terminal, avec les mêmes outils (éditeur, visionneuse, zip…).
- **Icônes selon le format** des fichiers : images, vidéos, audio, archives, code, scripts, configuration, documents, bases de données, clés et certificats.
- **Nouveau fichier** (bouton ＋ ou clic droit), ouvert aussitôt dans l'éditeur, et **Dupliquer** des fichiers et dossiers (« nom copie.txt »).
- **Compresser en zip** (bouton 📦 ou clic droit) un ou plusieurs fichiers et dossiers. Sur un serveur, l'archive est faite sur place (`zip`, ou Python), sans rien faire transiter par cet ordinateur.
- **SSH : dossier de départ** par hôte, où s'ouvrent ses sessions.

### Corrections

- La fenêtre qui demande une passphrase ou un mot de passe pour le gestionnaire de fichiers se valide avec Entrée.

## [0.5.0] - 2026-09-28

### Nouveautés

- **Fin des commandes longues signalée** : quand une commande d'au moins 10 secondes se termine alors que Ronnie est au second plan, une notification du système indique la commande, sa durée et si elle a échoué (avec son code). Si elle tournait dans un autre onglet, un ✓ vert ou un ✗ rouge s'affiche sur l'onglet jusqu'à ce que tu y reviennes (détail au survol). Réglable dans Paramètres > Général (activer, durée minimale).
- **Un nouvel onglet s'ouvre dans le dossier du terminal affiché**, comme le faisaient déjà les splits.
- **SSH : Ronnie suit le dossier courant sur le serveur**, quand le shell distant l'indique (OSC 7, ou le titre `utilisateur@machine: dossier` du bash par défaut de Debian et Ubuntu) :
  - l'en-tête du panneau l'affiche à côté de l'hôte ;
  - un split ouvre la nouvelle session dans le même dossier ;
  - le gestionnaire de fichiers (📁) s'ouvre sur ce dossier, et y retourne quand le terminal a changé de dossier depuis.
- **AppImage pour Linux** (Ubuntu, Debian, Fedora…) : `Ronnie-x86_64.AppImage`, un seul fichier à rendre exécutable puis lancer, sans FUSE 2 à installer. Il se met à jour lui-même, comme les autres versions.

### Corrections

- Le curseur « Taille de l'interface » ne s'emballe plus quand on le fait glisser : la nouvelle taille s'applique au relâchement.

## [0.4.0] - 2026-09-26

### Nouveautés

- **Choix de la méthode de connexion** par hôte, comme dans FileZilla : automatique (agent SSH), mot de passe enregistré, demander le mot de passe, interactif (code, double authentification) ou fichier de clé.
- Bouton **Parcourir…** pour choisir la clé privée dans le Finder ou l'Explorateur, et exemple de chemin adapté au système.
- Avertissement pour les clés PuTTY (.ppk), que ssh ne sait pas lire, avec la façon de les convertir.
- **Dupliquer** un profil ou un hôte SSH (clic droit). Un hôte copié s'ouvre dans l'éditeur, avec le même mot de passe enregistré, pour changer son adresse avant de l'enregistrer.
- En-tête des panneaux SSH : icônes seules (↻ reconnecter, ⚡ commandes, 📁 fichiers), le détail au survol.

### Changements

- **Mots de passe enregistrés sans le trousseau du système** : plus de demande d'accès à chaque connexion ou mise à jour. Ils sont chiffrés dans `passwords.json`, avec une clé rangée dans un autre fichier. Ceux enregistrés dans le trousseau par les versions précédentes sont à retaper une fois.

## [0.3.0] - 2026-09-26

### Nouveautés

- **Gestionnaire de fichiers façon FileZilla** pour chaque serveur SSH (bouton 📁 Fichiers dans l'en-tête, ⌘ E, ou clic droit sur l'hôte > Fichiers (SFTP)) : cet ordinateur à gauche, le serveur à droite. Transferts par double-clic ou glisser-déposer (y compris sur un dossier), dossiers entiers, file d'attente avec progression, vitesse et annulation, remplacer / ignorer les fichiers existants. Renommer, supprimer, nouveau dossier, **permissions** (grille rwx, valeur octale, récursif). Utilise la configuration ssh habituelle (clés, agent, rebond, mots de passe enregistrés) ; un mot de passe ou une nouvelle empreinte d'hôte sont demandés dans une fenêtre. Les dossiers sont mémorisés par serveur.
- Une ligne de transfert par fichier ou dossier sélectionné, chacune avec sa progression et son annulation.
- **⌘ + / ⌘ − / ⌘ 0 agrandissent toute l'interface** (barre latérale, paramètres, fichiers, terminal), de 60 à 200 %, mémorisé ; la taille du texte du terminal reste réglable à part.

### Sécurité et fiabilité du gestionnaire de fichiers

- Un serveur malveillant ne peut pas écrire en dehors du dossier de téléchargement (noms suspects comme `../../.zshrc` refusés, comme le fait OpenSSH).
- Les opérations récursives ne suivent jamais les liens symboliques ; les téléchargements passent par un fichier temporaire (jamais de fichier tronqué) et s'arrêtent si le serveur envoie plus que prévu.
- Une coupure réseau ou une session fermée est détectée (« Déconnecté », avec la raison, et bouton Reconnecter).
- Le temps de taper un mot de passe ou de lire une empreinte ne fait plus échouer la connexion ; la fenêtre indique quel serveur demande.
- Annulation immédiate, y compris d'un transfert en attente ; les fichiers ignorés sont signalés.
- Listes de milliers de fichiers fluides (seules les lignes visibles sont dessinées) ; envois jusqu'à 4× plus rapides vers un serveur lointain.

## [0.2.1] - 2026-09-25

Version de fiabilité et de sécurité, issue d'un audit complet.

### Sécurité

- **Liens** : sous Windows, un lien piégé (`…&commande`) pouvait lancer une commande au clic. Les liens s'ouvrent désormais sans passer par un interpréteur de commandes. Seuls les liens web s'ouvrent directement ; les autres (`file://`, schémas d'applications, chemins) demandent confirmation et montrent leur vraie cible.
- **Mots de passe SSH** : ils ne sont plus lisibles par un autre programme via Ronnie. Seule la fenêtre de Ronnie les donne, et seulement aux connexions ssh qu'elle a lancées, une fois par connexion. Le mot de passe d'un hôte n'est plus envoyé à son hôte de rebond.
- Mises à jour : téléchargement refusé sans empreinte SHA-256, délais maximums.
- Fichiers de configuration et historiques lisibles par toi seul ; hôtes SSH commençant par « - » refusés.
- Coller plusieurs lignes dans un programme qui les exécuterait immédiatement demande confirmation. Réglage pour interdire aux programmes de modifier le presse-papiers.
- CI : actions épinglées, permissions minimales.

### Fiabilité

- Une config illisible ne peut plus faire perdre d'historiques ni la session ; une session illisible est mise de côté au lieu d'être écrasée.
- Les éléments qu'une version ne sait pas lire sont mis de côté au lieu de rendre toute la config inutilisable.
- Écritures sûres (synchronisées sur le disque), copie de secours quotidienne `config.json.bak`, et « Réinitialiser » garde une copie de secours.
- Après une mise à jour, la nouvelle fenêtre ne démarre plus en lecture seule.
- Linux : les mots de passe du trousseau survivent au redémarrage.
- Windows : le mot de passe SSH enregistré fonctionne à chaque connexion (plus seulement la première).
- Fermer un onglet ne peut plus faire agir une fenêtre ouverte sur l'onglet voisin.
- Les commandes tapées dans Ronnie rejoignent aussi l'historique habituel du shell.
- Journal `ronnie.log`, rapports de plantage, `ronnie --version`.

### Performances

- **0 % de CPU au repos**, même avec un `npm run dev` en cours : l'app ne se réveille plus que quand il se passe quelque chose.
- La recherche dans le texte et la détection des serveurs locaux ne ralentissent plus pendant qu'un programme écrit beaucoup.

### Nouveautés

- **Taille du texte** : ⌘ + / ⌘ − / ⌘ 0, mémorisée, aussi réglable dans les paramètres.
- **Longueur du défilement** réglable.

## [0.2.0] - 2026-09-25

### Nouveautés

- **Historique propre à chaque terminal** : chaque panneau garde ses commandes (↑), même après fermeture. En rouvrant un profil, chaque panneau retrouve les siennes. Un nouveau panneau démarre avec l'historique habituel du shell.
- **Recherche dans un terminal** (⌘ F, ou la loupe de l'en-tête) : dans tout le texte affiché, défilement compris, avec les occurrences surlignées et un compteur. Un second mode (⌘ R) cherche parmi les commandes tapées dans le panneau : Entrée l'écrit au prompt, ⌘ ↩ la lance.
- **Commandes enregistrées** (⚡ dans l'en-tête, ou clic droit > Commandes) : générales ou propres à un profil ou un hôte SSH. Un clic écrit la commande au prompt sans la lancer.
- **Badge « live »** : un halo vert autour de l'onglet tant qu'un programme tourne dedans.
- **Serveurs locaux cliquables** : les adresses `localhost`, `127.0.0.1` et `0.0.0.0` affichées par un programme (Vite, API…) deviennent des boutons dans l'en-tête du panneau.
- **Groupes de profils locaux**, comme pour les hôtes SSH (glisser-déposer, « Déplacer vers »).
- **Modifier un profil** (clic droit) : nom, couleur, dossier de chaque panneau et commandes enregistrées.
- **Raccourcis personnalisables** dans Paramètres > Raccourcis, avec détection des doublons.
- **⌘ K** vide le terminal ; **⌘ + flèches** passe au panneau voisin (sinon début / fin de ligne) ; **⌘ ⌫** efface la ligne.
- **Barre de menus macOS** : Paramètres, Recharger Ronnie, Quitter, menu Fenêtre.
- **Paramètres** : nouvel onglet Informations (version, mises à jour, liens GitHub) en premier, taille fixe quel que soit l'onglet, profils et hôtes SSH présentés par groupe, bouton **Réinitialiser** (avec confirmation).
- **Thème « Ronnie »** : noir profond, rouge sang et or. Le logo suit la couleur du thème.

### Améliorations

- Une seule instance de Ronnie écrit la configuration : une seconde fenêtre passe en lecture seule et le signale.
- La configuration garde les réglages qu'une autre version ne connaît pas, au lieu de les effacer.
- Les builds de développement utilisent leur propre configuration et affichent un badge DEV.
- Les symboles des raccourcis (⌘ ⇧ ⌥ ⌫ ↩) s'affichent correctement et sont espacés.
- Splash screen un peu plus lent, fenêtre « Fermer quand même ? » plus claire.

### Corrections

- Les commandes enregistrées pouvaient disparaître quand une ancienne version tournait en même temps.
- Des profils rangés dans d'anciens groupes n'apparaissaient plus dans la barre latérale.

## [0.1.0] - 2026-09-25

Première version publique : terminal rapide en Rust avec onglets, splits, profils sauvegardés, hôtes SSH (import de `~/.ssh/config`, mots de passe dans le trousseau), 12 thèmes, confirmation avant de fermer un programme en cours, et mises à jour automatiques depuis GitHub.
