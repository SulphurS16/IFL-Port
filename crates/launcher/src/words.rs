//! The launcher's own words in the languages the game's texts come in, beside those both programs share (`config::texts`). Everything is written in English and passed
//! through `say`; what has no entry stays English.

use config::texts;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static LANGUAGE: AtomicUsize = AtomicUsize::new(0);
/// The language the settings choose: one by its name, or the first of the system's that there is.
pub fn choose(setting: &str) {
    texts::read_in(|| LANGUAGE.load(Relaxed));
    let one = |l: &str| match l {
        "english" | "en" => Some(0),
        "french" | "fr" => Some(1),
        "spanish" | "es" => Some(2),
        "portuguese" | "pt" => Some(3),
        _ => None,
    };
    let systems = || if sdl::loaded() { sdl::languages().iter().find_map(|l| one(l)) } else { None };
    LANGUAGE.store(one(setting).or_else(systems).unwrap_or(0), Relaxed);
}
pub fn say(english: &str) -> &str {
    if WORDS.iter().any(|w| w[0] == english) { texts::of(WORDS, english) } else { texts::say(english) }
}
/// The same with something put in for each `{}`, one after the other.
pub fn fill(english: &str, with: &[&str]) -> String {
    texts::put(say(english), with)
}

const WORDS: &[[&str; 4]] = &[
    ["nothing", "rien", "nada", "nada"],
    ["Settings and saves were taken over from {}. Nothing there was changed.", "Réglages et sauvegardes repris de {}. Rien n'y a été modifié.", "Se tomaron los ajustes y las partidas de {}. Allí no se cambió nada.", "Os ajustes e jogos salvos foram trazidos de {}. Nada foi alterado lá."],
    ["The settings and saves in {} couldn't all be taken over: {}. They are still there.", "Les réglages et sauvegardes de {} n'ont pas tous pu être repris : {}. Ils s'y trouvent toujours.", "No se pudieron tomar todos los ajustes y partidas de {}: {}. Siguen allí.", "Nem todos os ajustes e jogos salvos de {} puderam ser trazidos: {}. Eles continuam lá."],
    ["The settings can't be written: {}", "Impossible d'écrire les réglages : {}", "No se pueden guardar los ajustes: {}", "Não foi possível gravar os ajustes: {}"],
    ["Play", "Jouer", "Jugar", "Jogar"],
    ["Starts the game.", "Lance le jeu.", "Inicia el juego.", "Inicia o jogo."],
    ["The game's files are being looked at.", "Les fichiers du jeu sont en cours d'examen.", "Se están revisando los archivos del juego.", "Os arquivos do jogo estão sendo examinados."],
    ["The game's files aren't right. See Game Files.", "Les fichiers du jeu ne conviennent pas. Voir Fichiers du jeu.", "Los archivos del juego no están bien. Mira Archivos del juego.", "Os arquivos do jogo não estão certos. Veja Arquivos do jogo."],
    ["Game Files", "Fichiers du jeu", "Archivos del juego", "Arquivos do jogo"],
    ["What the game needs to know before it starts. Everything else is in the game itself: Options, PC Settings.", "Ce que le jeu doit savoir avant de démarrer. Tout le reste est dans le jeu : Options, Réglages PC.", "Lo que el juego necesita saber antes de empezar. Todo lo demás está en el juego: Opciones, Ajustes de PC.", "O que o jogo precisa saber antes de começar. Todo o resto está no próprio jogo: Opções, Ajustes de PC."],
    ["Back them up, bring a backup back, or import saves from elsewhere.", "En faire une copie, en reprendre une, ou importer des sauvegardes d'ailleurs.", "Copiarlas, recuperar una copia o importar partidas de otro lugar.", "Copiá-los, recuperar uma cópia ou importar jogos salvos de outro lugar."],
    ["none yet", "aucune", "ninguna aún", "nenhum ainda"],
    ["Help", "Aide", "Ayuda", "Ajuda"],
    ["When something is wrong: safe mode, new settings, the logs. Shortcuts, and taking everything off this PC.", "Quand quelque chose ne va pas : mode sans échec, réglages neufs, journaux. Les raccourcis, et tout retirer de ce PC.", "Cuando algo anda mal: modo seguro, ajustes nuevos, registros. Accesos directos, y quitar todo de esta PC.", "Quando algo dá errado: modo de segurança, ajustes novos, registros. Atalhos, e tirar tudo deste PC."],
    ["Quit", "Quitter", "Salir", "Sair"],
    ["Closes this window.", "Ferme cette fenêtre.", "Cierra esta ventana.", "Fecha esta janela."],
    ["Your Copy of the Game", "Votre copie du jeu", "Tu copia del juego", "Sua cópia do jogo"],
    ["Choose the folder", "Choisir le dossier", "Elegir la carpeta", "Escolher a pasta"],
    ["Choose another folder", "Choisir un autre dossier", "Elegir otra carpeta", "Escolher outra pasta"],
    ["The folder of your dump: the one with CUSA00575 and CUSA00575-patch in it, or the one with eboot.bin if you put the update into the game. Nothing is copied or changed: the game is played from there.", "Le dossier de votre copie : celui qui contient CUSA00575 et CUSA00575-patch, ou celui avec eboot.bin si vous avez mis la mise à jour dans le jeu. Rien n'est copié ni modifié : le jeu est joué depuis là.", "La carpeta de tu copia: la que contiene CUSA00575 y CUSA00575-patch, o la que tiene eboot.bin si pusiste la actualización dentro del juego. No se copia ni se cambia nada: se juega desde ahí.", "A pasta da sua cópia: a que contém CUSA00575 e CUSA00575-patch, ou a que tem eboot.bin se você pôs a atualização dentro do jogo. Nada é copiado nem alterado: o jogo roda a partir dali."],
    ["Continue", "Continuer", "Continuar", "Continuar"],
    ["The game's files are there and can be played.", "Les fichiers du jeu sont là et peuvent être joués.", "Los archivos del juego están y se pueden jugar.", "Os arquivos do jogo estão lá e podem ser jogados."],
    ["First the game's files have to be right.", "Il faut d'abord les bons fichiers du jeu.", "Primero tienen que estar bien los archivos del juego.", "Primeiro os arquivos do jogo precisam estar certos."],
    ["press to stop", "appuyer pour arrêter", "presiona para parar", "pressione para parar"],
    ["done", "terminé", "listo", "pronto"],
    ["Read every byte", "Lire chaque octet", "Leer cada byte", "Ler cada byte"],
    ["Compares all 12 GB with how they should be. It takes from a few seconds to a few minutes, by how fast the disk is. Worth it when the game stops at the same place again and again.", "Compare les 12 Go avec ce qu'ils doivent être. Cela prend de quelques secondes à quelques minutes, selon la vitesse du disque. Utile quand le jeu s'arrête toujours au même endroit.", "Compara los 12 GB con cómo deberían ser. Tarda de unos segundos a unos minutos, según la velocidad del disco. Vale la pena si el juego se detiene siempre en el mismo lugar.", "Compara os 12 GB com o que deveriam ser. Leva de alguns segundos a alguns minutos, conforme a velocidade do disco. Vale a pena quando o jogo para sempre no mesmo lugar."],
    ["What is there", "Ce qu'il y a", "Lo que hay", "O que há"],
    ["A moment: the graphics card is being looked at.", "Un instant : la carte graphique est en cours d'examen.", "Un momento: se está revisando la tarjeta gráfica.", "Um momento: a placa de vídeo está sendo examinada."],
    ["All of this can be changed at any time, here or in the game.", "Tout cela peut être changé à tout moment, ici ou dans le jeu.", "Todo esto se puede cambiar en cualquier momento, aquí o en el juego.", "Tudo isso pode ser mudado a qualquer momento, aqui ou no jogo."],
    ["Choose for this PC", "Choisir pour ce PC", "Elegir para esta PC", "Escolher para este PC"],
    ["Looks at the graphics card, the processor and the memory, and sets the graphics by them.", "Examine la carte graphique, le processeur et la mémoire, et règle les graphismes en conséquence.", "Revisa la tarjeta gráfica, el procesador y la memoria, y ajusta los gráficos según ellos.", "Examina a placa de vídeo, o processador e a memória, e ajusta os gráficos de acordo."],
    ["looking", "examen", "revisando", "examinando"],
    ["Shortcuts", "Raccourcis", "Accesos directos", "Atalhos"],
    ["Finish", "Terminer", "Terminar", "Concluir"],
    ["Back up now", "Copier maintenant", "Copiar ahora", "Copiar agora"],
    ["Copies all your saves. The game makes such copies by itself too, at each start and while you play.", "Copie toutes vos sauvegardes. Le jeu fait aussi ces copies lui-même, à chaque démarrage et pendant le jeu.", "Copia todas tus partidas. El juego también hace estas copias solo, en cada inicio y mientras juegas.", "Copia todos os seus jogos salvos. O jogo também faz essas cópias sozinho, a cada início e enquanto você joga."],
    ["Saves from a PS4 or elsewhere, once they are decrypted. Choose the folder they lie in; each gets a place of its own, nothing is written over.", "Des sauvegardes d'une PS4 ou d'un émulateur, une fois déchiffrées. Choisissez leur dossier ; chacune reçoit sa propre place, rien n'est écrasé.", "Partidas de una PS4 o de un emulador, una vez descifradas. Elige la carpeta donde están; cada una recibe su propio lugar, no se sobrescribe nada.", "Jogos salvos de um PS4 ou de um emulador, depois de descriptografados. Escolha a pasta onde estão; cada um recebe um lugar próprio, nada é substituído."],
    ["Open the folder", "Ouvrir le dossier", "Abrir la carpeta", "Abrir a pasta"],
    ["Your saves", "Vos sauvegardes", "Tus partidas", "Seus jogos salvos"],
    ["Back up now makes one; the game makes them by itself while you play.", "Copier maintenant en fait une ; le jeu en fait lui-même pendant que vous jouez.", "Copiar ahora hace una; el juego las hace solo mientras juegas.", "Copiar agora faz uma; o jogo as faz sozinho enquanto você joga."],
    ["Everything stays as it is.", "Tout reste tel quel.", "Todo queda como está.", "Tudo fica como está."],
    ["Your saves of now are backed up first, then these take their place.", "Vos sauvegardes actuelles sont d'abord copiées, puis celles-ci prennent leur place.", "Primero se copian tus partidas actuales y luego estas ocupan su lugar.", "Primeiro seus jogos salvos atuais são copiados, depois estes tomam o lugar deles."],
    ["Each gets a place of its own, nothing is written over.", "Chacune reçoit sa propre place, rien n'est écrasé.", "Cada una recibe su propio lugar, no se sobrescribe nada.", "Cada um recebe um lugar próprio, nada é substituído."],
    ["Start in safe mode", "Démarrer en mode sans échec", "Iniciar en modo seguro", "Iniciar em modo de segurança"],
    ["Starts the game once with settings as on a PS4, in a window. Your own settings stay as they are. For when a setting keeps the game from starting.", "Lance le jeu une fois avec des réglages comme sur PS4, dans une fenêtre. Vos propres réglages restent tels quels. Pour quand un réglage empêche le jeu de démarrer.", "Inicia el juego una vez con ajustes como en una PS4, en una ventana. Tus propios ajustes quedan como están. Para cuando un ajuste impide que el juego inicie.", "Inicia o jogo uma vez com ajustes como em um PS4, em uma janela. Seus próprios ajustes ficam como estão. Para quando um ajuste impede o jogo de iniciar."],
    ["Check the game's files", "Vérifier les fichiers du jeu", "Revisar los archivos del juego", "Verificar os arquivos do jogo"],
    ["Whether they are all there, and undamaged.", "S'ils sont tous là, et intacts.", "Si están todos y sin daños.", "Se estão todos lá, e intactos."],
    ["Reset the settings", "Réinitialiser les réglages", "Restablecer los ajustes", "Redefinir os ajustes"],
    ["All settings and keys as they come. The old ones are kept beside them.", "Tous les réglages et touches comme à l'origine. Les anciens sont gardés à côté.", "Todos los ajustes y teclas como vienen. Los anteriores se guardan al lado.", "Todos os ajustes e teclas como vêm. Os antigos ficam guardados ao lado."],
    ["Open the logs", "Ouvrir les journaux", "Abrir los registros", "Abrir os registros"],
    ["What the game wrote down each time it ran, the newest last. They hold no names and no personal folders.", "Ce que le jeu a noté à chaque lancement, le plus récent en dernier. Sans noms ni dossiers personnels.", "Lo que el juego anotó cada vez que corrió, lo más nuevo al final. Sin nombres ni carpetas personales.", "O que o jogo anotou a cada vez que rodou, o mais novo por último. Sem nomes nem pastas pessoais."],
    ["Remove from this PC", "Retirer de ce PC", "Quitar de esta PC", "Remover deste PC"],
    ["Takes away what the port has put on this PC: settings, prepared files, logs, shortcuts, and the saves only if you say so.", "Retire ce que le portage a mis sur ce PC : réglages, fichiers préparés, journaux, raccourcis, et les sauvegardes seulement si vous le dites.", "Quita lo que el port puso en esta PC: ajustes, archivos preparados, registros, accesos directos, y las partidas solo si lo dices.", "Tira o que o port colocou neste PC: ajustes, arquivos preparados, registros, atalhos, e os jogos salvos só se você quiser."],
    ["They are chosen anew for this PC. The old settings and keys are kept in the folder settings-before-reset.", "Ils sont choisis à nouveau pour ce PC. Les anciens réglages et touches sont gardés dans le dossier settings-before-reset.", "Se eligen de nuevo para esta PC. Los ajustes y teclas anteriores se guardan en la carpeta settings-before-reset.", "São escolhidos de novo para este PC. Os ajustes e teclas antigos ficam na pasta settings-before-reset."],
    ["stays", "reste", "se queda", "fica"],
    ["goes", "part", "se va", "sai"],
    ["There is none.", "Il n'y en a pas.", "No hay.", "Não há."],
    ["Remove these", "Retirer ceci", "Quitar esto", "Remover estes"],
    ["Asks once more.", "Demande encore une fois.", "Pregunta una vez más.", "Pergunta mais uma vez."],
    ["Nothing is chosen.", "Rien n'est choisi.", "No hay nada elegido.", "Nada foi escolhido."],
    ["This can't be undone. Your copy of the game stays where it is.", "C'est irréversible. Votre copie du jeu reste où elle est.", "Esto no se puede deshacer. Tu copia del juego se queda donde está.", "Isso não pode ser desfeito. Sua cópia do jogo fica onde está."],
    ["Removed", "Retiré", "Quitado", "Removido"],
    ["Open this program's folder", "Ouvrir le dossier de ce programme", "Abrir la carpeta de este programa", "Abrir a pasta deste programa"],
    ["Delete it, and nothing of the port is left on this PC. Your copy of the game is where you put it.", "Supprimez-le, et il ne reste rien du portage sur ce PC. Votre copie du jeu est où vous l'avez mise.", "Bórrala, y no queda nada del port en esta PC. Tu copia del juego está donde la pusiste.", "Apague-a, e nada do port fica neste PC. Sua cópia do jogo está onde você a colocou."],
    ["The Game Stopped", "Le jeu s'est arrêté", "El juego se detuvo", "O jogo parou"],
    ["Look at the game's files", "Regarder les fichiers du jeu", "Mirar los archivos del juego", "Ver os arquivos do jogo"],
    ["Which of them are missing or wrong, and what to do.", "Lesquels manquent ou ne conviennent pas, et que faire.", "Cuáles faltan o están mal, y qué hacer.", "Quais faltam ou estão errados, e o que fazer."],
    ["Start it again", "Le relancer", "Iniciarlo de nuevo", "Iniciar de novo"],
    ["A damaged file can stop the game at the same place each time.", "Un fichier endommagé peut arrêter le jeu chaque fois au même endroit.", "Un archivo dañado puede detener el juego siempre en el mismo lugar.", "Um arquivo danificado pode parar o jogo sempre no mesmo lugar."],
    ["Open its log", "Ouvrir son journal", "Abrir su registro", "Abrir seu registro"],
    ["The folder with what the game wrote down; the newest file is of this time. Send that one when you report it.", "Le dossier avec ce que le jeu a noté ; le fichier le plus récent est celui de cette fois. Envoyez-le si vous signalez le problème.", "La carpeta con lo que el juego anotó; el archivo más nuevo es de esta vez. Envía ese si lo reportas.", "A pasta com o que o jogo anotou; o arquivo mais novo é desta vez. Envie esse se for relatar."],
    ["Back to the start", "Retour au début", "Volver al inicio", "Voltar ao início"],
    ["Leads to this window.", "Mène à cette fenêtre.", "Lleva a esta ventana.", "Leva a esta janela."],
    ["not right", "à revoir", "no está bien", "não está certo"],
    ["This port plays your own copy of the game: the American version, CUSA00575, with its update 1.04, dumped from your PS4 and decrypted with your own tools. It comes with nothing of the game.", "Ce portage joue votre propre copie du jeu : la version américaine, CUSA00575, avec sa mise à jour 1.04, extraite de votre PS4 et déchiffrée avec vos propres outils. Il ne contient rien du jeu.", "Este port usa tu propia copia del juego: la versión estadounidense, CUSA00575, con su actualización 1.04, extraída de tu PS4 y descifrada con tus propias herramientas. No trae nada del juego.", "Este port usa a sua própria cópia do jogo: a versão americana, CUSA00575, com a atualização 1.04, extraída do seu PS4 e descriptografada com as suas próprias ferramentas. Ele não traz nada do jogo."],
    ["Chosen for this PC and its {}. Change what you like.", "Choisi pour ce PC et sa {}. Changez ce que vous voulez.", "Elegido para esta PC y su {}. Cambia lo que quieras.", "Escolhido para este PC e sua {}. Mude o que quiser."],
    ["The game is ready to play.", "Le jeu est prêt.", "El juego está listo.", "O jogo está pronto."],
    ["Bring back the saves of {}?", "Reprendre les sauvegardes du {} ?", "¿Recuperar las partidas del {}?", "Recuperar os jogos salvos de {}?"],
    ["Import these saves?", "Importer ces sauvegardes ?", "¿Importar estas partidas?", "Importar estes jogos salvos?"],
    ["Put all settings back to how they come?", "Remettre tous les réglages comme à l'origine ?", "¿Volver todos los ajustes a como vienen?", "Voltar todos os ajustes a como vêm?"],
    ["Choose what goes. Your copy of the game is never touched.", "Choisissez ce qui part. Votre copie du jeu n'est jamais touchée.", "Elige lo que se va. Tu copia del juego nunca se toca.", "Escolha o que sai. Sua cópia do jogo nunca é tocada."],
    ["Really remove these?", "Vraiment les retirer ?", "¿Quitar esto de verdad?", "Remover mesmo estes?"],
    ["The game's program (ifl) isn't beside this one. Unzip the whole download into one folder.", "Le programme du jeu (ifl) n'est pas à côté de celui-ci. Décompressez tout le téléchargement dans un seul dossier.", "El programa del juego (ifl) no está junto a este. Descomprime toda la descarga en una sola carpeta.", "O programa do jogo (ifl) não está ao lado deste. Descompacte todo o download em uma só pasta."],
    ["Step {} of {}", "Étape {} sur {}", "Paso {} de {}", "Passo {} de {}"],
    ["Version {}", "Version {}", "Versión {}", "Versão {}"],
    ["The shortcut couldn't be changed: {}", "Le raccourci n'a pas pu être changé : {}", "No se pudo cambiar el acceso directo: {}", "Não foi possível mudar o atalho: {}"],
    ["All your saves are backed up.", "Toutes vos sauvegardes sont copiées.", "Todas tus partidas están copiadas.", "Todos os seus jogos salvos foram copiados."],
    ["There are no saves yet.", "Il n'y a pas encore de sauvegarde.", "Todavía no hay partidas.", "Ainda não há jogos salvos."],
    ["Nothing has changed since the last backup.", "Rien n'a changé depuis la dernière copie.", "Nada cambió desde la última copia.", "Nada mudou desde a última cópia."],
    ["Nothing was backed up: {}", "Rien n'a été copié : {}", "No se copió nada: {}", "Nada foi copiado: {}"],
    ["These saves are back. What they replaced is among the backups.", "Ces sauvegardes sont de retour. Ce qu'elles ont remplacé est parmi les copies.", "Estas partidas están de vuelta. Lo que reemplazaron está entre las copias.", "Estes jogos salvos estão de volta. O que eles substituíram está entre as cópias."],
    ["They can be loaded in the game now.", "Elles peuvent être chargées dans le jeu.", "Ya se pueden cargar en el juego.", "Já podem ser carregados no jogo."],
    ["{} of {} were imported. {}", "{} sur {} ont été importées. {}", "Se importaron {} de {}. {}", "{} de {} foram importados. {}"],
    ["The settings are as they come, chosen for this PC.", "Les réglages sont comme à l'origine, choisis pour ce PC.", "Los ajustes están como vienen, elegidos para esta PC.", "Os ajustes estão como vêm, escolhidos para este PC."],
    ["What you chose is gone.", "Ce que vous avez choisi est parti.", "Lo que elegiste se fue.", "O que você escolheu foi removido."],
    ["Some of it couldn't be removed: {}", "Une partie n'a pas pu être retirée : {}", "Una parte no se pudo quitar: {}", "Parte não pôde ser removida: {}"],
    ["Prepared files and logs", "Fichiers préparés et journaux", "Archivos preparados y registros", "Arquivos preparados e registros"],
    ["What the game makes again when it is needed.", "Ce que le jeu refait quand il en a besoin.", "Lo que el juego vuelve a hacer cuando hace falta.", "O que o jogo refaz quando precisa."],
    ["Settings and keys", "Réglages et touches", "Ajustes y teclas", "Ajustes e teclas"],
    ["On the desktop and in the menu of programs.", "Sur le bureau et dans le menu des programmes.", "En el escritorio y en el menú de programas.", "Na área de trabalho e no menu de programas."],
    ["Saves and their backups", "Sauvegardes et leurs copies", "Partidas y sus copias", "Jogos salvos e suas cópias"],
    ["Everything you have played.", "Tout ce que vous avez joué.", "Todo lo que has jugado.", "Tudo o que você jogou."],
    ["Reading was stopped.", "La lecture a été arrêtée.", "Se detuvo la lectura.", "A leitura foi interrompida."],
    ["Not everything is as it should be: what is wrong stands beside each part.", "Tout n'est pas comme il faut : ce qui ne va pas est écrit à côté de chaque partie.", "No todo está como debería: lo que está mal aparece junto a cada parte.", "Nem tudo está como deveria: o que está errado aparece ao lado de cada parte."],
    ["Every byte is as it should be.", "Chaque octet est comme il faut.", "Cada byte está como debe.", "Cada byte está como deveria."],
    ["The graphics card didn't answer; the settings are as on a PS4. ({})", "La carte graphique n'a pas répondu ; les réglages sont comme sur PS4. ({})", "La tarjeta gráfica no respondió; los ajustes son como en una PS4. ({})", "A placa de vídeo não respondeu; os ajustes estão como em um PS4. ({})"],
    ["There is no save of this game in that folder.", "Il n'y a pas de sauvegarde de ce jeu dans ce dossier.", "No hay partidas de este juego en esa carpeta.", "Não há jogo salvo deste jogo nessa pasta."],
    ["Shortcut on the desktop", "Raccourci sur le bureau", "Acceso directo en el escritorio", "Atalho na área de trabalho"],
    ["Shortcut in the Start menu", "Raccourci dans le menu Démarrer", "Acceso directo en el menú Inicio", "Atalho no menu Iniciar"],
    ["Entry in the applications menu", "Entrée dans le menu des applications", "Entrada en el menú de aplicaciones", "Entrada no menu de aplicativos"],
    ["Almost Ready", "Presque prêt", "Casi listo", "Quase pronto"],
    ["Wait until it is done", "Attendre que ce soit fait", "Esperar a que termine", "Esperar terminar"],
    ["The game starts by itself then. What is made now is kept: it is needed once, and again after an update of the graphics driver.", "Le jeu démarre alors tout seul. Ce qui est fait maintenant est gardé : c'est nécessaire une fois, puis après une mise à jour du pilote graphique.", "El juego inicia solo entonces. Lo que se hace ahora se conserva: hace falta una vez, y de nuevo tras una actualización del controlador gráfico.", "O jogo inicia sozinho depois. O que é feito agora fica guardado: é preciso uma vez, e de novo após uma atualização do driver de vídeo."],
    ["Play now", "Jouer maintenant", "Jugar ahora", "Jogar agora"],
    ["The rest is made while you play. Until then the game can stand still for a moment where something is seen for the first time.", "Le reste se fait pendant que vous jouez. D'ici là, le jeu peut se figer un instant là où quelque chose est vu pour la première fois.", "El resto se hace mientras juegas. Hasta entonces el juego puede detenerse un momento donde algo se ve por primera vez.", "O resto é feito enquanto você joga. Até lá, o jogo pode parar por um momento onde algo é visto pela primeira vez."],
    ["Everything else is on the next page. The game is prepared for your graphics card meanwhile, once; you can play before that is done.", "Tout le reste est à la page suivante. Pendant ce temps, le jeu est préparé pour votre carte graphique, une seule fois ; vous pouvez jouer avant la fin.", "Todo lo demás está en la página siguiente. Mientras tanto el juego se prepara para tu tarjeta gráfica, una sola vez; puedes jugar antes de que termine.", "Todo o resto está na próxima página. Enquanto isso o jogo é preparado para a sua placa de vídeo, uma única vez; você pode jogar antes de terminar."],
    ["The game starts as soon as it is prepared for your graphics card.", "Le jeu démarre dès qu'il est préparé pour votre carte graphique.", "El juego inicia en cuanto esté preparado para tu tarjeta gráfica.", "O jogo inicia assim que estiver preparado para a sua placa de vídeo."],
    ["The game is still being prepared for your graphics card.", "Le jeu est encore en préparation pour votre carte graphique.", "El juego todavía se está preparando para tu tarjeta gráfica.", "O jogo ainda está sendo preparado para a sua placa de vídeo."],
    ["Preparing the game for your graphics card: {} %", "Préparation du jeu pour votre carte graphique : {} %", "Preparando el juego para tu tarjeta gráfica: {} %", "Preparando o jogo para a sua placa de vídeo: {} %"],
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_is_there_in_every_language() {
        for w in WORDS {
            assert!(w.iter().all(|t| !t.is_empty()) && WORDS.iter().filter(|o| o[0] == w[0]).count() == 1, "{}", w[0]);
            // (A sentence is one in every language, and has as many gaps.)
            assert!(w.iter().all(|t| t.ends_with(['.', '?', '!']) == w[0].ends_with(['.', '?', '!']) && t.matches("{}").count() == w[0].matches("{}").count()), "{}", w[0]);
        }
        for c in config::exit::ALL {
            let (what, todo) = config::exit::says(c as u32);
            choose("portuguese");
            assert!(say(what) != what && (todo.is_empty() || say(todo) != todo), "{what} {todo}");
        }
    }
}
