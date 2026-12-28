# Livechat Overlay

Application de bureau Windows x64 pour afficher les messages et médias envoyés par vos amis sur Discord. La fenêtre transparente reste au premier plan sur l’écran principal. Seule la croix à côté du pseudo intercepte les clics.

## Installer l’overlay sur Windows x64

L’application est portable. Si vous avez déjà `livechat-overlay.exe`, passez directement à l’étape 3. Vous pouvez l’utiliser sans installer Rust, Node.js ou Electron.

1. Connectez-vous à GitHub. Dans le dépôt, ouvrez **Actions → Windows** et choisissez la dernière exécution réussie déclenchée par un **push** sur la branche souhaitée. Pour tester une PR issue d’un fork, ouvrez **Actions** dans le dépôt de la branche source.
2. Dans **Artifacts** (artefacts), cliquez sur **livechat-overlay-windows-x64**. Faites un clic droit sur le ZIP téléchargé puis choisissez **Extraire tout**. Si vous ne trouvez pas l’archive, consultez le [guide illustré de GitHub](https://docs.github.com/fr/actions/how-tos/manage-workflow-runs/download-workflow-artifacts). Après 14 jours, l’archive expire. Utilisez alors une compilation plus récente ou [compilez depuis les sources](#compilation).
3. Quittez toute ancienne version depuis son icône près de l’horloge. Placez `livechat-overlay.exe` dans son dossier définitif, par exemple `Documents\Livechat Overlay`. Pour une mise à jour, remplacez l’ancien fichier au même endroit. L’exécutable est non signé, vérifiez sa provenance.
4. Double-cliquez sur `livechat-overlay.exe`. Si Windows signale que WebView2 manque, installez le [runtime Microsoft Edge WebView2 Evergreen](https://developer.microsoft.com/fr-fr/microsoft-edge/webview2/) puis relancez l’overlay.

## Vérifier le premier lancement

1. Cherchez l’icône dans la zone de notification près de l’horloge, y compris parmi les icônes masquées. L’overlay est transparent quand aucun message ne s’affiche.
2. Double-cliquez sur cette icône ou appuyez sur **Ctrl + Alt + O**. Le voyant distingue la connexion au relais et, si le bot le signale, l’état de Discord. En cas de refus d’accès, consultez la section [Accès et confidentialité](#accès-et-confidentialité).
3. Cliquez sur **Afficher un message de test** pour vérifier la position et la taille, même sans bot. Le test remplace le contenu en cours pendant dix secondes.

La fermeture de la configuration laisse l’overlay actif. Pour arrêter le contenu, cliquez sur la croix ou appuyez sur **Ctrl + Alt + X**. Pour fermer l’application, faites un clic droit sur l’icône et choisissez **Quitter**.

### Démarrage avec Windows

Au premier lancement, l’application s’inscrit au démarrage de Windows. Pour l’éviter, décochez **Lancer à l’ouverture de session Windows** dans la configuration. Ce choix est définitif, l’application ne réactive jamais l’option d’elle-même. Un refus déjà enregistré dans l’ancienne version ou dans les applications de démarrage de Windows est respecté.

### Passage depuis la version Electron

Fermez l’ancienne version avant de lancer celle-ci, sinon les deux clients peuvent recevoir le même message et se disputer les raccourcis. Les réglages existants sont relus dans `%APPDATA%\livechat-overlay\settings.json`. Les changements s’appliquent en direct et sont enregistrés après une courte pause. Un fichier JSON illisible est préservé. En cas d’erreur persistante, sauvegardez ce fichier et corrigez-le ou renommez-le, application fermée.

**Placez le portable dans son dossier définitif avant de le lancer.** Si l’ancien démarrage Windows est actif, la version optimisée le transfère vers ce fichier. Elle reconnaît les deux noms `livechat-overlay 1.0.0.exe` et `livechat-overlay.exe` sous l’entrée `electron.app.Electron`. Elle vérifie la nouvelle entrée `livechat-overlay` avant de retirer l’ancienne.

Le transfert respecte les désactivations dans Windows et dans les anciens réglages. Il laisse les autres applications et copies portables intactes. Si vous aviez renommé l’ancien fichier, vérifiez les applications de démarrage dans Windows. La case de la configuration permet de gérer le démarrage de cette copie. Rétablir les réglages d’affichage et de son ne modifie pas cette option.

### Mises à jour

Environ 15 secondes après son lancement, puis toutes les six heures, l’application optimisée consulte la dernière release GitHub du dépôt. Si son tag est plus récent que la version installée, une fenêtre propose trois choix.

- **Oui** ouvre dans le navigateur le fichier `livechat-overlay.exe` de la release, une archive compatible ou la page de téléchargement. Quittez ensuite l’application et remplacez l’ancien fichier. Les réglages sont conservés.
- **Non** ignore cette version. La suivante sera proposée.
- **Annuler** reporte la proposition au prochain lancement.

**Rechercher une mise à jour…** dans le menu de l’icône lance la vérification à la demande, y compris pour une version ignorée. Si une recherche est déjà en cours, si le numéro de version est illisible ou si le navigateur ne s’ouvre pas, un message vous en informe. Vous pouvez aussi consulter la [dernière version stable](https://github.com/Ridzen1/livechat-overlay/releases/latest). Les brouillons et les préversions ne sont jamais proposés.

### Raccourcis

| Combinaison | Action |
|---|---|
| Ctrl + Alt + O | Ouvrir la configuration |
| Ctrl + Alt + P | Parcourir les quatre coins, dans le sens horaire |
| Ctrl + Alt + ↑ / ↓ | Modifier la taille de 10 points, entre 30 et 150 % |
| Ctrl + Alt + → / ← | Modifier le volume de 10 points, entre 0 et 100 % |
| Ctrl + Alt + X | Arrêter et masquer le contenu en cours |

Le menu de l’icône propose les mêmes commandes et signale les raccourcis déjà pris. Les valeurs par défaut sont un volume de 100 %, une taille de 70 %, le coin supérieur droit et le format YouTube automatique.

## Discord et médias

Dans le salon **#livechat**, envoyez directement une image, une vidéo, un message vocal, un fichier audio ou un lien HTTP(S), avec ou sans légende. Seul le texte sans média exige la commande `!livechat`. La première pièce jointe compatible a priorité sur les liens. Sans pièce jointe compatible, le premier lien valide devient le média et le reste du message sert de légende.

Le [bot de la PR nº 3](https://github.com/Ridzen1/livechat/pull/3) exclut les spoilers du relais automatique, gère les suppressions et permet de protéger le flux par un secret. La [version précédente](https://github.com/Ridzen1/livechat/tree/88c64d7e72bdf8fb0d1d2dbbc6aed69a0284d811) peut relayer les pièces jointes masquées. Vérifiez la version déployée avant de partager un contenu privé.

| Message Discord | Résultat attendu |
|---|---|
| `Regarde https://youtu.be/M7lc1UVf-VE?t=30 ici` | Vidéo à 30 secondes avec la légende « Regarde ici » |
| `!livechat Bonjour les amis` | Texte seul |
| `Voici la vidéo` avec des pièces jointes | Première image ou vidéo admissible avec la légende |
| `!livechat https://giphy.com/gifs/confused-YsTs5ltWtEhnq` | GIF intégré |
| Message vocal, fichier audio ou lien direct vers un `.mp3` | Son seul, rien ne s’affiche |
| `!livechat !son https://x.com/…/status/…` | Son de la vidéo, sans image ni légende |

Un son ne montre ni pseudo, ni légende, ni croix, même en cas d’échec. Arrêtez-le avec **Ctrl + Alt + X**. `!son` fonctionne avec les vidéos directes, Twitter/X, TikTok et Instagram. YouTube exige un lecteur visible, donc `!son` y est sans effet. L’envoi d’un fichier audio en pièce jointe suppose que le bot le relaie.

L’ancienne version du bot nécessite toujours la commande. L’overlay reconstitue le texte si le premier mot a été placé dans `url`. Il peut retrouver un média connu au milieu du texte en l’absence de pièce jointe. Une page web ordinaire n’est pas un média lisible.

Le client écoute `wss://livechat-bot-0m01.onrender.com`. Le serveur diffuse un objet JSON à chaque client connecté.

```json
{
  "type": "play_media",
  "messageId": "1234567890123456789",
  "url": "https://example.org/clip.mp4",
  "contentType": "video/mp4",
  "text": "Regarde ça",
  "author": "Alice",
  "avatar": "https://example.org/avatar.png"
}
```

`url` peut valoir `null`. Les champs `messageId` et `contentType` sont facultatifs. Le type MIME aide à lire un fichier sans extension. Une trame `{"type":"delete_media","messageId":"1234567890123456789"}` retire uniquement le contenu correspondant, même en attente de chargement. L’identifiant reste dans Rust. Une trame `{"type":"bot_status","online":false}` signale une perte de connexion à Discord, distincte d’une déconnexion du relais.

En cas de coupure du relais ou de Discord, l’overlay retire le contenu identifié par le bot et annule les messages en attente. Cela évite de conserver un média supprimé hors connexion. Un aperçu local reste visible.

### Accès et confidentialité

**Le flux est partagé par tous les clients connectés et public par défaut.** Pour un groupe privé, utilisez la version synchronisée du serveur, limitez les salons avec `LIVECHAT_CHANNEL_ID` côté bot et définissez le même `LIVECHAT_TOKEN` secret sur le serveur et dans l’environnement de chaque client. Redémarrez les programmes concernés. Sans restriction de salon, les commandes explicites sont aussi acceptées ailleurs.

Utilisez un secret aléatoire distinct du jeton Discord, de 1 à 256 caractères ASCII visibles sans espace. Ne copiez jamais `DISCORD_TOKEN` sur le poste client. Si la variable est absente ou vide, la connexion est anonyme. Sinon, Rust envoie un en-tête `Authorization: Bearer` uniquement à l’ouverture du canal sécurisé du bot. Le jeton est retiré de l’environnement du processus avant la création de WebView2 et n’est inscrit ni dans les réglages ni dans les journaux. Un refus HTTP 401 ou 403 apparaît dans la configuration. Corrigez la variable et relancez le client.

Les hébergeurs reçoivent les demandes de médias et d’avatars. Twitter/X passe par vxTwitter ou FxTwitter et TikTok par TikWM. Instagram utilise une vue privée muette détruite après la recherche de la vidéo. Les URL avec identifiants, les adresses locales littérales, les noms simples et les suffixes `.local` et `.localhost` sont filtrés. Ce contrôle ne vérifie pas les adresses obtenues par DNS.

### Lecture

- Un nouveau message remplace le précédent. Les textes, images et GIF restent dix secondes. Les vidéos disparaissent à la fin de la lecture. Pour un direct, utilisez le raccourci d’arrêt.
- Les fichiers GIF et WebP directs, les pages Tenor `/view/`, Giphy `/gifs/`, `/stickers/` ou `/embed/` et GIFDB `/gif/…html` sont reconnus. Conservez les paramètres de signature des pièces jointes Discord. Leur lien peut expirer.
- Les liens YouTube `watch`, `youtu.be`, `shorts`, `live`, `v` et `embed` acceptent notamment `t=1m30s` et `start=90`. Un lien YouTube dans le texte est aussi reconnu en l’absence d’URL média. En mode automatique, les Shorts utilisent le format 9:16 et les autres liens le 16:9. Le changement de format conserve la lecture et une taille minimale de 200 × 200 pixels.
- Le lecteur officiel utilise le [mode de confidentialité avancé de YouTube](https://support.google.com/youtube/answer/171780?hl=fr) via `www.youtube-nocookie.com`. YouTube peut toujours refuser l’intégration ou demander une connexion. La fenêtre laisse passer les clics et ne permet pas de répondre à cette demande. La désactivation des sous-titres dépend des fonctions disponibles dans le lecteur.
- Les codecs et les plateformes externes peuvent limiter la lecture. Après un échec ou un chargement trop long, une erreur s’affiche brièvement. La résolution reprend normalement au prochain message.

## Compilation

Utilisez Rust stable avec la cible `x86_64-pc-windows-msvc`, les outils de compilation Visual C++ et le SDK Windows.

```powershell
cargo run --locked
cargo build --release --locked
```

Le binaire est généré dans `target\release\livechat-overlay.exe`. La configuration Cargo lie le runtime C de façon statique pour Windows x64. Le cache WebView2 est distinct des réglages et se trouve dans `%LOCALAPPDATA%\livechat-overlay\WebView2`.

L’overlay vide le cache disque WebView2 au premier moment libre puis chaque semaine. La configuration affiche la date et l’heure du dernier nettoyage réussi. Après un échec, un nouvel essai est prévu dans une heure. **Vider le cache des médias** permet de le demander plus tôt. Le nettoyage attend toujours la fin de la lecture. Les cookies, le stockage local, les réglages et l’ancien cache Electron sont conservés.

Si un média arrive pendant le nettoyage, la lecture attend la fin de l’opération, même en cas d’échec. En cas d’envois successifs, seul le dernier est retenu. Sa suppression dans Discord, la commande d’arrêt ou un aperçu annulent la lecture en attente.

Le logo se trouve dans `assets/`. `icon.svg` est le dessin principal et `icon-small.svg` sa version simplifiée pour les tailles de 24 pixels et moins. `icon.ico` réunit toutes les tailles, incorporées à l’exécutable par `build.rs`.

Le workflow Windows vérifie le formatage, Clippy, les tests hors ligne et la compilation optimisée. Seules les exécutions déclenchées par un push publient l’archive.

Rust gère Win32, les raccourcis, la zone de notification, la connexion au bot, les réglages, la résolution des liens et le cycle de vie des médias. Les fichiers de `ui/` sont incorporés à l’exécutable. WebView2 affiche le HTML et les deux adaptateurs JavaScript relient le DOM et l’API du lecteur aux commandes Rust. Une origine virtuelle interceptée en mémoire fournit le contexte du lecteur sans ouvrir de serveur HTTP local. Seules les demandes vidéo vers `video.twimg.com` reçoivent un en-tête `Referer` vide.

L’overlay repasse au premier plan toutes les cinq secondes sans prendre le focus. Si sa vue plante ou ne répond plus pendant une quinzaine de secondes, elle est recréée automatiquement, au plus une fois toutes les dix secondes. Le contenu en cours est alors perdu, mais la connexion au bot est conservée. Après un gel du PC ou une sortie de veille, la connexion au bot est renouvelée.

### Publier une version

1. Augmentez `version` dans `Cargo.toml`, puis lancez `cargo check` pour mettre à jour `Cargo.lock`.
2. Compilez avec `cargo build --release --locked`, ou récupérez l’archive du workflow Windows.
3. Créez une release GitHub dont le tag est ce numéro, par exemple `3.0.0`, et joignez un seul exécutable x64, nommé exactement `livechat-overlay.exe`. Les autres `.exe` et les fichiers vides sont ignorés. Sa description apparaît dans la fenêtre de mise à jour.

Le tag doit correspondre à la version compilée. S’il est plus élevé, l’application proposera sans fin la version déjà installée. Sans exécutable disponible, les archives reconnues sont `livechat-overlay-windows-x64.zip`, `livechat-overlay.zip` et `Livechat.zip`. Pour tout autre nom, le client ouvre la page de la release.

## Vérifications

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Les tests par défaut utilisent un faux bot local et des données de test. Le transfert du démarrage se teste dans deux clés volatiles du registre, hors des entrées de démarrage réelles. Les contrôles suivants nécessitent un bureau Windows interactif ou un accès réseau. Lancez-les séparément depuis un terminal sans `LIVECHAT_TOKEN`. Ils laissent les réglages réels et le démarrage Windows intacts.

```powershell
cargo test --locked desktop_smoke -- --ignored
cargo test --locked desktop_transparency -- --ignored
cargo test --locked tray_smoke -- --ignored
cargo test --locked cache_during_playback_requests -- --ignored
cargo test --locked view_recovers_after_a_crash_or_a_freeze -- --ignored
cargo test --locked overlay_returns_to_the_front -- --ignored
cargo test --locked late_signals_and_repaired_settings -- --ignored
cargo test --locked sound_plays_with_nothing_on_screen -- --ignored
cargo test --locked gif_playback -- --ignored
cargo test --locked twitter_playback -- --ignored
cargo test --locked youtube_playback -- --ignored
cargo test --locked tiktok_playback -- --ignored
cargo test --locked instagram_playback -- --ignored
cargo test --locked production_bot -- --ignored
```

Le premier test vérifie les réglages, la sauvegarde, le cache différé, les états du bot, la suppression d’une image et un lecteur YouTube simulé. Il produit `target\test-profile\configuration.png`. Le deuxième contrôle la transparence, le passage des clics et la croix dans les quatre coins sur un écran actif et dégagé. Le troisième crée brièvement l’icône et tente d’enregistrer les sept raccourcis. Fermez toute autre instance pour éviter les conflits.

`cache_during_playback_requests` simule la fin du nettoyage pour contrôler les arrivées, annulations, suppressions et reprises de lecture, ainsi que le délai de reprise après échec.

`view_recovers_after_a_crash_or_a_freeze` provoque un vrai plantage de la vue et simule une vue bloquée. `overlay_returns_to_the_front` place une autre fenêtre devant l’overlay et attend son retour.

`gif_playback` vérifie les dimensions des images reçues des trois services. Les quatre tests vidéo chargent des vidéos publiques avec le son coupé dans un profil WebView2 isolé. Ils vérifient que le temps de lecture progresse après le passage du volume à 90 %. Pour changer de vidéo, utilisez la variable d’environnement correspondante (`TWITTER_URL`, `YOUTUBE_URL`, `TIKTOK_URL` ou `INSTAGRAM_URL`). Un refus de lecture du service fait échouer le test.

Seul `production_bot` contacte le bot distant. Il vérifie la connexion anonyme sécurisée, la réponse au ping WebSocket et la fermeture du canal, sans envoyer de message au salon Discord. Un serveur en mode privé refusera ce test.

Le test inter-dépôts `livechat_relay` nécessite Node.js et une copie de confiance de la version synchronisée du bot avec ses dépendances installées. Il lance le relais sur la boucle locale avec un secret de test et simule les événements Discord. Pour lancer la suite complète, indiquez le dossier du bot dans le terminal de test.

```powershell
$env:LIVECHAT_BOT_DIR = "../livechat"
cargo test --release --locked -- --include-ignored --test-threads=1
```
