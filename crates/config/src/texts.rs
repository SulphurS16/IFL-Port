//! The port's own words on its pages, in the languages the game's texts come in: English, French, the Spanish of Latin America, the Portuguese of Brazil.
//!
//! Whoever writes something writes it in English and passes it through `say`; what has no entry stays English. (The settings' file has its own notes, in English.)

use std::sync::OnceLock;

/// Which column of the tables the player reads: whoever knows says so (`read_in`).
static LANGUAGE: OnceLock<fn() -> usize> = OnceLock::new();
fn language() -> usize {
    LANGUAGE.get().map_or(0, |f| f())
}
/// Which language the player reads: 0 English, 1 French, 2 the Spanish of Latin America, 3 the Portuguese of Brazil.
pub fn read_in(which: fn() -> usize) {
    let _ = LANGUAGE.set(which);
}
/// A text of the port's in the player's language.
pub fn say(english: &str) -> &str {
    of(WORDS, english)
}
/// The same from a table of the caller's own.
pub fn of<'a>(words: &'static [[&'static str; 4]], english: &'a str) -> &'a str {
    let l = language();
    if l == 0 {
        return english;
    }
    words.iter().find(|w| w[0] == english).map_or(english, |w| w[l])
}
/// The same with something put in for each `{}`, one after the other.
pub fn fill(english: &str, with: &[&str]) -> String {
    put(say(english), with)
}
pub fn put(text: &str, with: &[&str]) -> String {
    let mut parts = text.split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (i, p) in parts.enumerate() {
        out += with.get(i).copied().unwrap_or_default();
        out += p;
    }
    out
}
/// What a setting does, for beside the list.
pub fn help(key: &str) -> Option<&'static str> {
    HELP.iter().find(|h| h.0 == key).map(|h| h.1[language()])
}

const HELP: [(&str, [&str; 4]); 48] = [
    ("game.folder", ["The folder your copy of the game lies in.", "Le dossier où se trouve votre copie du jeu.", "La carpeta donde está tu copia del juego.", "A pasta onde está a sua cópia do jogo."]),
    ("display.window", [
        "Borderless: over the whole screen, and quick to leave.\n\nWindowed: in a frame.\n\nExclusive: the screen is the game's alone, with the resolution and refresh rate chosen here.\n\nAlt+Enter and F11 change between a window and the whole screen.",
        "Sans bordure : sur tout l'écran, et facile à quitter.\n\nFenêtre : dans un cadre.\n\nExclusif : l'écran n'est qu'au jeu, avec la résolution et la fréquence choisies ici.\n\nAlt+Entrée et F11 passent de la fenêtre au plein écran.",
        "Sin bordes: en toda la pantalla, y fácil de dejar.\n\nVentana: en un marco.\n\nExclusiva: la pantalla es solo del juego, con la resolución y la frecuencia elegidas aquí.\n\nAlt+Enter y F11 cambian entre ventana y pantalla completa.",
        "Sem bordas: em toda a tela, e fácil de sair.\n\nJanela: em uma moldura.\n\nExclusiva: a tela é só do jogo, com a resolução e a frequência escolhidas aqui.\n\nAlt+Enter e F11 alternam entre janela e tela cheia.",
    ]),
    ("display.monitor", ["Which screen the game is on.", "L'écran sur lequel le jeu s'affiche.", "La pantalla en la que está el juego.", "A tela em que o jogo aparece."]),
    ("display.refresh_rate", [
        "How often the screen shows a new picture. Only in exclusive fullscreen; otherwise it stays as on the desktop.",
        "Combien de fois par seconde l'écran affiche une nouvelle image. Seulement en plein écran exclusif ; sinon, comme sur le bureau.",
        "Cuántas veces por segundo la pantalla muestra una imagen nueva. Solo en pantalla completa exclusiva; si no, queda como en el escritorio.",
        "Quantas vezes por segundo a tela mostra uma nova imagem. Só em tela cheia exclusiva; caso contrário, fica como na área de trabalho.",
    ]),
    ("display.resolution", [
        "The size of the picture. The screen's own is the sharpest.",
        "La taille de l'image. Celle de l'écran est la plus nette.",
        "El tamaño de la imagen. El de la pantalla es el más nítido.",
        "O tamanho da imagem. O da tela é o mais nítido.",
    ]),
    ("display.frame_limit", [
        "The most pictures a second. The game keeps its speed at any number.\n\nThe screen's: as many as it can show. None: as many as this PC can make.",
        "Le nombre maximal d'images par seconde. Le jeu garde sa vitesse quel qu'il soit.\n\nCelui de l'écran : autant qu'il peut en afficher. Aucune : autant que ce PC peut en produire.",
        "La cantidad máxima de imágenes por segundo. El juego mantiene su velocidad con cualquiera.\n\nEl de la pantalla: tantas como pueda mostrar. Ninguno: tantas como esta PC pueda producir.",
        "O máximo de imagens por segundo. O jogo mantém sua velocidade com qualquer número.\n\nO da tela: tantas quantas ela pode mostrar. Nenhum: tantas quantas este PC consegue produzir.",
    ]),
    ("display.v_sync", [
        "On: the picture never tears.\n\nFast: no tearing either, and less delay, if this PC makes more pictures than the screen can show.\n\nOff: the least delay, but the picture can tear.",
        "Oui : l'image ne se déchire jamais.\n\nRapide : pas de déchirure non plus, et moins de délai, si ce PC produit plus d'images que l'écran n'en affiche.\n\nNon : le délai le plus court, mais l'image peut se déchirer.",
        "Sí: la imagen nunca se corta.\n\nRápida: tampoco se corta, y hay menos demora, si esta PC produce más imágenes de las que la pantalla muestra.\n\nNo: la menor demora, pero la imagen puede cortarse.",
        "Sim: a imagem nunca se rasga.\n\nRápida: também sem cortes, e com menos atraso, se este PC produzir mais imagens do que a tela mostra.\n\nNão: o menor atraso, mas a imagem pode se rasgar.",
    ]),
    ("display.hdr_brightness", [
        "How bright the picture is on a screen set to HDR.\n\nAs on the desktop: white is as bright as everywhere else on this screen.\n\n100 %: as on the PS4, where it was made for a dark room.",
        "La luminosité de l'image sur un écran réglé en HDR.\n\nComme sur le bureau : le blanc est aussi lumineux que partout ailleurs sur cet écran.\n\n100 % : comme sur la PS4, où elle était faite pour une pièce sombre.",
        "El brillo de la imagen en una pantalla con HDR.\n\nComo en el escritorio: el blanco es tan brillante como en el resto de esta pantalla.\n\n100 %: como en la PS4, donde estaba hecho para una habitación oscura.",
        "O brilho da imagem em uma tela com HDR.\n\nComo na área de trabalho: o branco é tão brilhante quanto no resto desta tela.\n\n100 %: como no PS4, onde era feito para uma sala escura.",
    ]),
    ("display.low_latency", [
        "Each frame begins as late as it can, so that what you do is seen sooner: with V-Sync, and when the graphics card is the slow part.\n\nBoost: NVIDIA cards also keep their clocks up. Takes more power.",
        "Chaque image commence le plus tard possible, pour que vos actions se voient plus tôt : avec la V-Sync, et quand la carte graphique est la partie lente.\n\nBoost : les cartes NVIDIA gardent aussi leurs fréquences élevées. Consomme davantage.",
        "Cada cuadro empieza lo más tarde posible, para que lo que haces se vea antes: con V-Sync, y cuando la tarjeta gráfica es la parte lenta.\n\nBoost: las tarjetas NVIDIA además mantienen altas sus frecuencias. Consume más energía.",
        "Cada quadro começa o mais tarde possível, para que o que você faz apareça antes: com V-Sync, e quando a placa de vídeo é a parte lenta.\n\nBoost: as placas NVIDIA também mantêm os clocks altos. Consome mais energia.",
    ]),
    ("display.pictures_between", [
        "Draws up to three more pictures between two of the game's frames, for smoother movement.\n\nAuto: as many as the graphics card has time for.",
        "Dessine jusqu'à trois images de plus entre deux images du jeu, pour des mouvements plus fluides.\n\nAuto : autant que la carte graphique en a le temps.",
        "Dibuja hasta tres imágenes más entre dos cuadros del juego, para un movimiento más fluido.\n\nAuto: tantas como la tarjeta gráfica tenga tiempo de hacer.",
        "Desenha até três imagens a mais entre dois quadros do jogo, para movimentos mais suaves.\n\nAuto: tantas quantas a placa de vídeo tiver tempo de fazer.",
    ]),
    ("graphics.render_scale", [
        "How large the scene is drawn. Less is faster, more is sharper. DLSS, FSR and XeSS bring a smaller scene back to the full size. The menus are always sharp.",
        "La taille à laquelle la scène est dessinée. Moins, c'est plus rapide ; plus, c'est plus net. DLSS, FSR et XeSS ramènent une scène plus petite à la taille complète. Les menus sont toujours nets.",
        "El tamaño con que se dibuja la escena. Menos es más rápido, más es más nítido. DLSS, FSR y XeSS devuelven una escena más pequeña al tamaño completo. Los menús siempre son nítidos.",
        "O tamanho em que a cena é desenhada. Menos é mais rápido, mais é mais nítido. DLSS, FSR e XeSS trazem uma cena menor de volta ao tamanho completo. Os menus são sempre nítidos.",
    ]),
    ("display.overlay", [
        "Shows in the upper left corner how many pictures a second there are.\n\nEverything: also the slowest hundredth of them, and how busy the graphics card and the processor are.",
        "Affiche en haut à gauche le nombre d'images par seconde.\n\nTout : aussi le centième le plus lent, et la charge de la carte graphique et du processeur.",
        "Muestra arriba a la izquierda cuántas imágenes por segundo hay.\n\nTodo: también la centésima parte más lenta, y la carga de la tarjeta gráfica y del procesador.",
        "Mostra no canto superior esquerdo quantas imagens por segundo há.\n\nTudo: também o centésimo mais lento, e a carga da placa de vídeo e do processador.",
    ]),
    ("graphics.field_of_view", [
        "How wide you see while playing, in degrees from side to side on a 16:9 screen. A wider screen sees more at its sides.\n\n70 is the game's own.",
        "L'étendue de ce que vous voyez en jouant, en degrés d'un côté à l'autre sur un écran 16:9. Un écran plus large en montre plus sur les côtés.\n\n70 est la valeur du jeu.",
        "Cuánto ves al jugar, en grados de lado a lado en una pantalla 16:9. Una pantalla más ancha muestra más a los lados.\n\n70 es el valor del juego.",
        "Quanto você vê ao jogar, em graus de lado a lado em uma tela 16:9. Uma tela mais larga mostra mais nas laterais.\n\n70 é o valor do jogo.",
    ]),
    ("graphics.camera_distance", [
        "How far the camera stays away while playing. 100 is the game's own distance.",
        "La distance de la caméra pendant le jeu. 100 est celle du jeu.",
        "La distancia de la cámara al jugar. 100 es la del juego.",
        "A distância da câmera ao jogar. 100 é a do jogo.",
    ]),
    ("graphics.smoothing", [
        "What smooths edges: the game's own way, NVIDIA DLSS (GeForce RTX cards), AMD FSR or Intel XeSS (all cards). The last three also bring a smaller scene back to the full size.",
        "Ce qui lisse les contours : la méthode du jeu, NVIDIA DLSS (cartes GeForce RTX), AMD FSR ou Intel XeSS (toutes les cartes). Les trois dernières ramènent aussi une scène plus petite à la taille complète.",
        "Lo que suaviza los bordes: el método del juego, NVIDIA DLSS (tarjetas GeForce RTX), AMD FSR o Intel XeSS (todas las tarjetas). Los tres últimos también devuelven una escena más pequeña al tamaño completo.",
        "O que suaviza as bordas: o método do jogo, NVIDIA DLSS (placas GeForce RTX), AMD FSR ou Intel XeSS (todas as placas). Os três últimos também trazem uma cena menor de volta ao tamanho completo.",
    ]),
    ("graphics.sharpening", ["Brings out fine detail.", "Fait ressortir les détails fins.", "Resalta los detalles finos.", "Realça os detalhes finos."]),
    ("graphics.texture_filtering", [
        "How sharp the ground and walls stay where you see them at a slant (anisotropic filtering). It costs little on most graphics cards.",
        "La netteté du sol et des murs vus de biais (filtrage anisotrope). Cela coûte peu sur la plupart des cartes graphiques.",
        "Qué tan nítidos se ven el suelo y las paredes en ángulo (filtrado anisotrópico). Cuesta poco en la mayoría de las tarjetas gráficas.",
        "Quão nítidos ficam o chão e as paredes vistos de lado (filtragem anisotrópica). Custa pouco na maioria das placas de vídeo.",
    ]),
    ("graphics.texture_detail", [
        "How fine the pictures on surfaces are: as on the PS4, or the large ones half as fine. Reduced is for graphics cards with little memory.",
        "La finesse des images sur les surfaces : comme sur PS4, ou les grandes deux fois moins fines. Réduit : pour les cartes graphiques avec peu de mémoire.",
        "Qué tan finas son las imágenes de las superficies: como en la PS4, o las grandes con la mitad de detalle. Reducido es para tarjetas gráficas con poca memoria.",
        "Quão finas são as imagens das superfícies: como no PS4, ou as grandes com metade do detalhe. Reduzido é para placas de vídeo com pouca memória.",
    ]),
    ("graphics.shadows", [
        "How fine shadows are: half as fine as on the PS4, as there, twice as fine, or four times as fine for the sun's.",
        "La finesse des ombres : deux fois moins fines que sur PS4, comme sur PS4, deux fois plus fines, ou quatre fois pour celles du soleil.",
        "Qué tan finas son las sombras: la mitad que en la PS4, como en ella, el doble de finas, o cuatro veces en las del sol.",
        "Quão finas são as sombras: metade do PS4, como nele, duas vezes mais finas, ou quatro vezes nas do sol.",
    ]),
    ("graphics.ray_traced_shadows", [
        "What the sun sees, worked out with rays: shadows are exact near and far, sharp close to what throws them and softer farther off. Much more work for the graphics card.",
        "Ce que voit le soleil, calculé par lancer de rayons : des ombres exactes de près comme de loin, nettes près de l'objet et plus douces en s'éloignant. Bien plus lourd pour la carte graphique.",
        "Lo que ve el sol, calculado con rayos: sombras exactas de cerca y de lejos, nítidas junto al objeto y más suaves al alejarse. Mucho más trabajo para la tarjeta gráfica.",
        "O que o sol vê, calculado com raios: sombras exatas de perto e de longe, nítidas junto ao objeto e mais suaves ao se afastar. Muito mais trabalho para a placa de vídeo.",
    ]),
    ("graphics.ray_traced_occlusion", [
        "How much light reaches corners, cracks and the ground under things, worked out with rays: more exact than the game's own way, and much more work for the graphics card.",
        "La lumière qui atteint les coins, les fissures et le sol sous les objets, calculée par lancer de rayons : plus exact que la méthode du jeu, mais bien plus lourd pour la carte graphique.",
        "Cuánta luz llega a las esquinas, las grietas y el suelo bajo los objetos, calculada con rayos: más exacto que el método del juego y mucho más trabajo para la tarjeta gráfica.",
        "Quanta luz chega aos cantos, às fendas e ao chão sob os objetos, calculada com raios: mais exato que o método do jogo e muito mais trabalho para a placa de vídeo.",
    ]),
    ("graphics.shadow_distance", [
        "How far off the sun's shadows are drawn. 100 is as on the PS4.",
        "Jusqu'à quelle distance les ombres du soleil sont affichées. 100 : comme sur PS4.",
        "Hasta qué distancia se dibujan las sombras del sol. 100 es como en la PS4.",
        "Até que distância as sombras do sol são desenhadas. 100 é como no PS4.",
    ]),
    ("graphics.detail_distance", [
        "How far off things keep their detail, and are drawn at all. 100 is as on the PS4; more needs a faster PC.",
        "Jusqu'à quelle distance les choses gardent leurs détails et sont affichées. 100 : comme sur PS4 ; plus demande un PC plus rapide.",
        "Hasta qué distancia las cosas conservan su detalle y se dibujan. 100 es como en la PS4; más exige una PC más rápida.",
        "Até que distância as coisas mantêm os detalhes e são desenhadas. 100 é como no PS4; mais exige um PC mais rápido.",
    ]),
    ("graphics.motion_blur", [
        "How much fast movement is blurred. 0 is off, 100 the game's own.",
        "À quel point les mouvements rapides sont flous. 0 : désactivé, 100 : comme dans le jeu.",
        "Cuánto se difuminan los movimientos rápidos. 0 es desactivado, 100 es como en el juego.",
        "Quanto os movimentos rápidos ficam borrados. 0 é desligado, 100 é como no jogo.",
    ]),
    ("graphics.depth_of_field", [
        "How much is blurred that the camera isn't focused on: in scenes, and while aiming.",
        "À quel point ce qui n'est pas au point est flou : dans les scènes et en visant.",
        "Cuánto se difumina lo que está fuera de foco: en las escenas y al apuntar.",
        "Quanto fica borrado o que está fora de foco: nas cenas e ao mirar.",
    ]),
    ("graphics.bloom", [
        "How far bright things glow into what is round them.",
        "À quel point les choses lumineuses rayonnent autour d'elles.",
        "Cuánto resplandecen las cosas brillantes a su alrededor.",
        "Quanto as coisas brilhantes resplandecem ao redor.",
    ]),
    ("graphics.lens_flares", [
        "Reflections of bright lights in the camera's lens.",
        "Les reflets des lumières vives dans l'objectif de la caméra.",
        "Los reflejos de luces brillantes en la lente de la cámara.",
        "Os reflexos de luzes fortes na lente da câmera.",
    ]),
    ("graphics.vignette", [
        "How much darker the picture is towards its corners.",
        "À quel point l'image s'assombrit vers les coins.",
        "Cuánto se oscurece la imagen hacia las esquinas.",
        "Quanto a imagem escurece em direção aos cantos.",
    ]),
    ("graphics.film_grain", ["Fine noise over the picture.", "Un léger bruit sur toute l'image.", "Un ruido fino sobre la imagen.", "Um ruído fino sobre a imagem."]),
    ("controls.mouse_sensitivity", [
        "How far the mouse turns the camera. Its movement is passed on as it is, without acceleration or smoothing.",
        "De combien la souris tourne la caméra. Son mouvement est transmis tel quel, sans accélération ni lissage.",
        "Cuánto gira la cámara el mouse. Su movimiento se transmite tal cual, sin aceleración ni suavizado.",
        "Quanto o mouse gira a câmera. O movimento é passado como é, sem aceleração nem suavização.",
    ]),
    ("controls.mouse_sensitivity_up_down", [
        "The same for looking up and down.",
        "La même chose pour regarder vers le haut et le bas.",
        "Lo mismo para mirar hacia arriba y abajo.",
        "O mesmo para olhar para cima e para baixo.",
    ]),
    ("controls.mouse_invert_sideways", [
        "The mouse to the right looks to the left.",
        "La souris vers la droite regarde à gauche.",
        "El mouse hacia la derecha mira a la izquierda.",
        "O mouse para a direita olha para a esquerda.",
    ]),
    ("controls.mouse_invert_up_down", ["The mouse forward looks down.", "La souris vers l'avant regarde en bas.", "El mouse hacia adelante mira hacia abajo.", "O mouse para a frente olha para baixo."]),
    ("sound.device", [
        "Which device plays. The system's choice is followed when it changes.",
        "Le périphérique qui joue le son. Le choix du système est suivi quand il change.",
        "Qué dispositivo suena. La elección del sistema se sigue cuando cambia.",
        "Qual dispositivo toca o som. A escolha do sistema é seguida quando muda.",
    ]),
    ("sound.speakers", [
        "Auto: as many as the device has. The system's 3D sound for headphones counts as surround.",
        "Auto : autant que le périphérique en a. Le son 3D du système pour casque compte comme surround.",
        "Auto: tantos como tenga el dispositivo. El sonido 3D del sistema para auriculares cuenta como envolvente.",
        "Auto: tantos quantos o dispositivo tiver. O som 3D do sistema para fones conta como surround.",
    ]),
    ("sound.volume", [
        "How loud everything is. Music, voices and effects have volumes of their own in the game's options.",
        "Le volume de l'ensemble. La musique, les voix et les effets ont leurs propres volumes dans les options du jeu.",
        "El volumen de todo. La música, las voces y los efectos tienen su propio volumen en las opciones del juego.",
        "O volume de tudo. Música, vozes e efeitos têm volumes próprios nas opções do jogo.",
    ]),
    ("sound.controller", [
        "What the PS4's controller plays from its own speaker is heard with everything else.\n\nOff: it isn't heard.",
        "Ce que la manette de la PS4 joue par son propre haut-parleur s'entend avec tout le reste.\n\nDésactivé : on ne l'entend pas.",
        "Lo que el control de la PS4 reproduce por su propio altavoz se oye con todo lo demás.\n\nNo: no se oye.",
        "O que o controle do PS4 toca pelo próprio alto-falante é ouvido com todo o resto.\n\nDesligado: não é ouvido.",
    ]),
    ("sound.mute_behind", [
        "No sound while another program is in front.",
        "Aucun son tant qu'un autre programme est au premier plan.",
        "Sin sonido mientras otro programa está al frente.",
        "Sem som enquanto outro programa estiver na frente.",
    ]),
    ("saves.folder", [
        "Where your saves lie: with the port, or where your system keeps saves. Those there are go along if the new folder has none. Any other folder can be written into the settings' file.",
        "Où se trouvent vos sauvegardes : avec le portage, ou là où votre système garde les sauvegardes. Celles qui existent suivent si le nouveau dossier n'en a pas. Tout autre dossier peut être écrit dans le fichier des réglages.",
        "Dónde están tus partidas: con el port, o donde tu sistema guarda las partidas. Las que hay van con ellas si la carpeta nueva no tiene ninguna. Cualquier otra carpeta se puede escribir en el archivo de ajustes.",
        "Onde ficam seus jogos salvos: com o port, ou onde seu sistema guarda jogos salvos. Os existentes vão junto se a nova pasta não tiver nenhum. Qualquer outra pasta pode ser escrita no arquivo de ajustes.",
    ]),
    ("saves.backups", [
        "All saves are copied by themselves, at each start and while you play. So many of these backups are kept.",
        "Toutes les sauvegardes sont copiées automatiquement, à chaque démarrage et pendant le jeu. C'est le nombre de copies gardées.",
        "Todas las partidas se copian solas, en cada inicio y mientras juegas. Se conserva esta cantidad de copias.",
        "Todos os jogos salvos são copiados sozinhos, a cada início e enquanto você joga. Esta é a quantidade de cópias mantidas.",
    ]),
    ("game.language", [
        "The language of voices and texts.\n\nAuto: the one your system is set to, if the game has it.",
        "La langue des voix et des textes.\n\nAuto : celle de votre système, si le jeu l'a.",
        "El idioma de las voces y los textos.\n\nAuto: el de tu sistema, si el juego lo tiene.",
        "O idioma das vozes e dos textos.\n\nAuto: o do seu sistema, se o jogo tiver.",
    ]),
    ("game.prompts", [
        "The buttons the game shows.\n\nAuto: those of what you have in hand, with your own keys, changing as you change it.",
        "Les touches que le jeu affiche.\n\nAuto : celles de ce que vous avez en main, avec vos propres touches, et elles changent avec lui.",
        "Los botones que muestra el juego.\n\nAuto: los de lo que tienes en la mano, con tus propias teclas, y cambian contigo.",
        "Os botões que o jogo mostra.\n\nAuto: os do que você tem em mãos, com as suas próprias teclas, mudando junto com você.",
    ]),
    ("game.menu_size", [
        "How large the pause menu and these pages are.\n\n100: over the whole screen, as on the PS4.",
        "La taille du menu de pause et de ces pages.\n\n100 : sur tout l'écran, comme sur la PS4.",
        "El tamaño del menú de pausa y de estas páginas.\n\n100: en toda la pantalla, como en la PS4.",
        "O tamanho do menu de pausa e destas páginas.\n\n100: na tela toda, como no PS4.",
    ]),
    ("game.hud_size", [
        "How large the HUD is: health, map, tasks. The reticle and the menus keep their size.",
        "La taille de l'interface de jeu : santé, carte, objectifs. Le réticule et les menus gardent la leur.",
        "El tamaño de la interfaz de juego: salud, mapa, objetivos. La mira y los menús conservan el suyo.",
        "O tamanho da interface do jogo: vida, mapa, objetivos. A mira e os menus mantêm o deles.",
    ]),
    ("game.hud_edges", [
        "How far the HUD stays away from the screen's edges.",
        "La distance entre l'interface de jeu et les bords de l'écran.",
        "La distancia entre la interfaz de juego y los bordes de la pantalla.",
        "A distância entre a interface do jogo e as bordas da tela.",
    ]),
    ("game.hud_width", [
        "On screens wider than 16:9, how far out the HUD lies.\n\n0: as on a 16:9 screen. 100: at the screen's own edges.",
        "Sur les écrans plus larges que 16:9, jusqu'où s'étend l'interface de jeu.\n\n0 : comme sur un écran 16:9. 100 : aux bords de l'écran.",
        "En pantallas más anchas que 16:9, hasta dónde llega la interfaz de juego.\n\n0: como en una pantalla 16:9. 100: en los bordes de la pantalla.",
        "Em telas mais largas que 16:9, até onde vai a interface do jogo.\n\n0: como em uma tela 16:9. 100: nas bordas da tela.",
    ]),
    ("game.skip_logos", [
        "The makers' logo before the title is left out.",
        "Le logo des créateurs avant l'écran titre n'est pas affiché.",
        "El logo de los creadores antes del título no se muestra.",
        "O logotipo dos criadores antes do título não é mostrado.",
    ]),
    ("game.hold_behind", [
        "The game stands still while another program is in front.",
        "Le jeu s'arrête tant qu'un autre programme est au premier plan.",
        "El juego se detiene mientras otro programa está al frente.",
        "O jogo para enquanto outro programa estiver na frente.",
    ]),
];

const WORDS: &[[&str; 4]] = &[
    // The settings.
    ["Window", "Fenêtre", "Ventana", "Janela"],
    ["Monitor", "Écran", "Monitor", "Monitor"],
    ["Refresh rate", "Fréquence d'affichage", "Frecuencia de actualización", "Taxa de atualização"],
    ["Resolution", "Résolution", "Resolución", "Resolução"],
    ["Frame rate limit", "Limite d'images par seconde", "Límite de cuadros por segundo", "Limite de quadros por segundo"],
    ["V-Sync", "V-Sync", "V-Sync", "V-Sync"],
    ["HDR brightness", "Luminosité HDR", "Brillo HDR", "Brilho HDR"],
    ["Low latency", "Faible latence", "Baja latencia", "Baixa latência"],
    ["Pictures between frames", "Images intermédiaires", "Imágenes intermedias", "Imagens intermediárias"],
    ["Performance overlay", "Affichage des performances", "Indicador de rendimiento", "Indicador de desempenho"],
    ["Everything", "Tout", "Todo", "Tudo"],
    ["Field of view", "Champ de vision", "Campo de visión", "Campo de visão"],
    ["Camera distance", "Distance de la caméra", "Distancia de la cámara", "Distância da câmera"],
    ["Render scale", "Échelle de rendu", "Escala de renderizado", "Escala de renderização"],
    ["Edge smoothing", "Lissage des contours", "Suavizado de bordes", "Suavização de bordas"],
    ["Sharpening", "Netteté", "Nitidez", "Nitidez"],
    ["Texture filtering", "Filtrage des textures", "Filtrado de texturas", "Filtragem de texturas"],
    ["Texture detail", "Détail des textures", "Detalle de texturas", "Detalhe das texturas"],
    ["Reduced", "Réduit", "Reducido", "Reduzido"],
    ["Ray-traced sun shadows", "Ombres du soleil par lancer de rayons", "Sombras del sol con trazado de rayos", "Sombras do sol com ray tracing"],
    ["Ray-traced ambient occlusion", "Occlusion ambiante par lancer de rayons", "Oclusión ambiental con trazado de rayos", "Oclusão de ambiente com ray tracing"],
    ["Shadow detail", "Détail des ombres", "Detalle de sombras", "Detalhe das sombras"],
    ["Shadow distance", "Distance des ombres", "Distancia de las sombras", "Distância das sombras"],
    ["Quality", "Qualité", "Calidad", "Qualidade"],
    ["Sets texture filtering, shadows and detail distance at one stroke: for a modest PC, as on the PS4, or beyond it. Each can be changed on its own, too.", "Règle d'un coup le filtrage des textures, les ombres et la distance de détail : pour un PC modeste, comme sur PS4, ou au-delà. Chacun peut aussi être changé seul.", "Ajusta de una vez el filtrado de texturas, las sombras y la distancia de detalle: para una PC modesta, como en la PS4 o más allá. Cada uno también se puede cambiar por separado.", "Ajusta de uma vez a filtragem de texturas, as sombras e a distância de detalhe: para um PC modesto, como no PS4 ou além dele. Cada um também pode ser mudado sozinho."],
    ["As on the PS4", "Comme sur PS4", "Como en la PS4", "Como no PS4"],
    ["Custom", "Personnalisé", "Personalizada", "Personalizada"],
    ["Low", "Bas", "Bajo", "Baixo"],
    ["High", "Élevé", "Alto", "Alto"],
    ["Highest", "Maximal", "Máximo", "Máximo"],
    ["Detail distance", "Distance de détail", "Distancia de detalle", "Distância de detalhe"],
    ["Motion blur", "Flou de mouvement", "Desenfoque de movimiento", "Desfoque de movimento"],
    ["Depth of field", "Profondeur de champ", "Profundidad de campo", "Profundidade de campo"],
    ["Bloom", "Halo lumineux", "Resplandor", "Brilho difuso"],
    ["Lens flares", "Reflets d'objectif", "Destellos de lente", "Reflexos de lente"],
    ["Vignette", "Vignettage", "Viñeta", "Vinheta"],
    ["Film grain", "Grain", "Grano de película", "Granulação"],
    ["Mouse sensitivity", "Sensibilité de la souris", "Sensibilidad del mouse", "Sensibilidade do mouse"],
    ["Mouse sensitivity, up and down", "Sensibilité verticale", "Sensibilidad vertical", "Sensibilidade vertical"],
    ["Invert the mouse, sideways", "Inverser l'horizontale", "Invertir en horizontal", "Inverter na horizontal"],
    ["Invert the mouse, up and down", "Inverser la verticale", "Invertir en vertical", "Inverter na vertical"],
    ["Sound device", "Périphérique audio", "Dispositivo de sonido", "Dispositivo de som"],
    ["Speakers", "Haut-parleurs", "Altavoces", "Alto-falantes"],
    ["Volume", "Volume", "Volumen", "Volume"],
    ["Controller's sounds", "Sons de la manette", "Sonidos del control", "Sons do controle"],
    ["Mute in the background", "Muet en arrière-plan", "Silenciar en segundo plano", "Silenciar em segundo plano"],
    ["Language", "Langue", "Idioma", "Idioma"],
    ["Button prompts", "Touches affichées", "Botones en pantalla", "Botões na tela"],
    ["Menu size", "Taille des menus", "Tamaño de los menús", "Tamanho dos menus"],
    ["HUD size", "Taille de l'interface", "Tamaño de la interfaz", "Tamanho da interface"],
    ["HUD distance from the edges", "Distance des bords", "Distancia a los bordes", "Distância das bordas"],
    ["HUD width on wide screens", "Largeur sur écrans larges", "Ancho en pantallas anchas", "Largura em telas largas"],
    ["Your copy of the game", "Votre copie du jeu", "Tu copia del juego", "Sua cópia do jogo"],
    ["Skip the logos", "Passer les logos", "Omitir los logos", "Pular os logotipos"],
    ["Pause in the background", "Pause en arrière-plan", "Pausar en segundo plano", "Pausar em segundo plano"],
    // The controls. (The actions as the game itself names them in its options.)
    ["Move forward", "Avancer", "Avanzar", "Mover para a frente"],
    ["Move back", "Reculer", "Retroceder", "Mover para trás"],
    ["Move left", "Aller à gauche", "Mover a la izquierda", "Mover para a esquerda"],
    ["Move right", "Aller à droite", "Mover a la derecha", "Mover para a direita"],
    ["Main attack", "Tirer", "Ataque principal", "Ataque principal"],
    ["Zoom", "Zoom", "Zoom", "Zoom"],
    ["Heavy attack", "Attaque lourde", "Ataque intenso", "Ataque forte"],
    ["Stasis attack", "Attaque de stase", "Inmovilizador", "Paralisar"],
    ["Jump", "Sauter", "Saltar", "Saltar"],
    ["Dash", "Sprinter", "Desplazamiento", "Correr"],
    ["Melee", "Attaquer", "Cuerpo a cuerpo", "Corpo a corpo"],
    ["Melee finisher", "Coup fort en mêlée", "Golpe final", "Finalizador"],
    ["Interact", "Interagir", "Interactuar", "Interagir"],
    ["Neon Singularity", "Singularité néon", "Singularidad de neón", "Singularidade de néon"],
    ["Ping", "Détection", "Poder", "Ativar"],
    ["Pause menu", "Menu de pause", "Menú de pausa", "Menu de pausa"],
    ["Directional button up", "Touche directionnelle haut", "Botón de dirección arriba", "Botão direcional para cima"],
    ["Directional button left", "Touche directionnelle gauche", "Botón de dirección izquierda", "Botão direcional esquerdo"],
    ["Directional button right", "Touche directionnelle droite", "Botón de dirección derecha", "Botão direcional direito"],
    ["Right stick pressed", "Joystick droit enfoncé", "Joystick derecho presionado", "Direcional direito pressionado"],
    ["Walking, running and climbing.", "Marcher, courir et grimper.", "Caminar, correr y trepar.", "Andar, correr e escalar."],
    ["Shoots what is aimed at.", "Tire sur ce qui est visé.", "Dispara a lo que se apunta.", "Atira no que está na mira."],
    ["Aims closer, for as long as it is held.", "Vise de plus près, tant qu'on la maintient.", "Apunta más de cerca mientras se mantiene.", "Mira mais de perto enquanto for mantido."],
    ["The strong shot.", "Le tir puissant.", "El disparo fuerte.", "O tiro forte."],
    ["Holds enemies in the air.", "Maintient les ennemis en l'air.", "Mantiene a los enemigos en el aire.", "Mantém os inimigos no ar."],
    ["Held in the air, she glides.", "Maintenue en l'air, elle plane.", "Si se mantiene en el aire, planea.", "Mantido no ar, ela plana."],
    ["A dash through the air or over the ground; held, light speed.", "Une ruée dans les airs ou au sol ; maintenue, vitesse de la lumière.", "Un impulso por el aire o el suelo; si se mantiene, velocidad de la luz.", "Uma arrancada no ar ou no chão; mantida, velocidade da luz."],
    ["Strikes who is near.", "Frappe qui est proche.", "Golpea a quien está cerca.", "Golpeia quem está perto."],
    ["Ends a fight at close quarters.", "Met fin à un combat rapproché.", "Termina una pelea cuerpo a cuerpo.", "Encerra uma luta de perto."],
    ["Drains neon, and whatever else the game asks for on the touchpad.", "Absorbe le néon, et tout ce que le jeu demande sur le pavé tactile.", "Absorbe neón y todo lo que el juego pida en el panel táctil.", "Absorve néon e tudo o que o jogo pedir no touchpad."],
    ["The strongest power, once it is charged. On a controller: down on the directional buttons.", "Le pouvoir le plus fort, une fois chargé. Sur une manette : touche directionnelle bas.", "El poder más fuerte, una vez cargado. En un control: abajo en los botones de dirección.", "O poder mais forte, depois de carregado. No controle: direcional para baixo."],
    ["Shows what is near and where to go. On a controller: the left stick pressed.", "Montre ce qui est proche et où aller. Sur une manette : joystick gauche enfoncé.", "Muestra lo que está cerca y a dónde ir. En un control: joystick izquierdo presionado.", "Mostra o que está perto e aonde ir. No controle: direcional esquerdo pressionado."],
    ["The map, the upgrades, the challenges and the options.", "La carte, les améliorations, les défis et les options.", "El mapa, las mejoras, los desafíos y las opciones.", "O mapa, as melhorias, os desafios e as opções."],
    ["Starts missions, races and graffiti where they stand.", "Lance missions, courses et graffitis là où ils se trouvent.", "Inicia misiones, carreras y grafitis donde están.", "Inicia missões, corridas e grafites onde eles estão."],
    ["Where the game asks for it.", "Là où le jeu le demande.", "Donde el juego lo pida.", "Onde o jogo pedir."],
    // The pages.
    ["PC Settings", "Réglages PC", "Ajustes de PC", "Ajustes de PC"],
    ["Settings", "Réglages", "Ajustes", "Ajustes"],
    ["Display and Graphics", "Affichage et graphismes", "Pantalla y gráficos", "Tela e gráficos"],
    ["Display", "Affichage", "Pantalla", "Tela"],
    ["Graphics", "Graphismes", "Gráficos", "Gráficos"],
    ["Effects", "Effets", "Efectos", "Efeitos"],
    ["Mouse", "Souris", "Mouse", "Mouse"],
    ["Keyboard and Mouse Buttons", "Clavier et boutons de souris", "Teclado y botones del mouse", "Teclado e botões do mouse"],
    ["Controller", "Manette", "Control", "Controle"],
    ["Sound", "Son", "Sonido", "Som"],
    ["Interface", "Interface", "Interfaz", "Interface"],
    ["Game", "Jeu", "Juego", "Jogo"],
    ["Quit Game", "Quitter le jeu", "Salir del juego", "Sair do jogo"],
    ["Resolution, frame rate, V-Sync, pictures between frames, DLSS, FSR and XeSS.", "Résolution, images par seconde, V-Sync, images intermédiaires, DLSS, FSR et XeSS.", "Resolución, cuadros por segundo, V-Sync, imágenes intermedias, DLSS, FSR y XeSS.", "Resolução, quadros por segundo, V-Sync, imagens intermediárias, DLSS, FSR e XeSS."],
    ["How the mouse turns the camera.", "Comment la souris tourne la caméra.", "Cómo el mouse gira la cámara.", "Como o mouse gira a câmera."],
    ["Which key does what.", "Quelle touche fait quoi.", "Qué hace cada tecla.", "O que cada tecla faz."],
    ["Which of the controller's buttons does what.", "Quelle touche de la manette fait quoi.", "Qué hace cada botón del control.", "O que cada botão do controle faz."],
    ["The device that plays, speakers, and volume.", "Le périphérique, les haut-parleurs et le volume.", "El dispositivo, los altavoces y el volumen.", "O dispositivo, os alto-falantes e o volume."],
    ["Button prompts, and what happens while another program is in front.", "Les touches affichées, et ce qui se passe quand un autre programme est au premier plan.", "Los botones en pantalla, y qué pasa mientras otro programa está al frente.", "Os botões na tela, e o que acontece enquanto outro programa está na frente."],
    ["Ends the game and goes back to the desktop.", "Ferme le jeu et revient au bureau.", "Cierra el juego y vuelve al escritorio.", "Fecha o jogo e volta à área de trabalho."],
    ["Go on playing", "Continuer à jouer", "Seguir jugando", "Continuar jogando"],
    ["Quit to the desktop", "Revenir au bureau", "Salir al escritorio", "Sair para a área de trabalho"],
    ["What was not saved is lost. The game saves by itself at every checkpoint, and you can save on the page of options.", "Ce qui n'a pas été sauvegardé est perdu. Le jeu sauvegarde lui-même à chaque point de contrôle, et vous pouvez sauvegarder sur la page des options.", "Lo que no se guardó se pierde. El juego guarda solo en cada punto de control, y puedes guardar en la página de opciones.", "O que não foi salvo se perde. O jogo salva sozinho a cada ponto de controle, e você pode salvar na página de opções."],
    ["Takes effect at the next start.", "Prend effet au prochain démarrage.", "Se aplica la próxima vez que inicies el juego.", "Vale a partir do próximo início."],
    // What a value is called.
    ["On", "Oui", "Sí", "Sim"],
    ["Off", "Non", "No", "Não"],
    ["Auto", "Auto", "Auto", "Auto"],
    ["Fast", "Rapide", "Rápida", "Rápida"],
    ["None", "Aucune", "Ninguno", "Nenhum"],
    ["One", "Une", "Una", "Uma"],
    ["Two", "Deux", "Dos", "Duas"],
    ["Three", "Trois", "Tres", "Três"],
    ["The screen's", "Celle de l'écran", "La de la pantalla", "A da tela"],
    ["The window's", "Celle de la fenêtre", "La de la ventana", "A da janela"],
    ["The game's own", "Celui du jeu", "El del juego", "O do jogo"],
    ["As sideways", "Comme l'horizontale", "Como en horizontal", "Como na horizontal"],
    ["Borderless", "Sans bordure", "Sin bordes", "Sem bordas"],
    ["Windowed", "Dans une fenêtre", "En ventana", "Em janela"],
    ["Exclusive", "Plein écran exclusif", "Exclusiva", "Exclusiva"],
    ["The main one", "L'écran principal", "El principal", "O principal"],
    ["As on the desktop", "Comme sur le bureau", "Como en el escritorio", "Como na área de trabalho"],
    ["The system's choice", "Le choix du système", "La elección del sistema", "A escolha do sistema"],
    ["Stereo", "Stéréo", "Estéreo", "Estéreo"],
    ["Surround", "Surround", "Envolvente", "Surround"],
    ["Keyboard and mouse", "Clavier et souris", "Teclado y mouse", "Teclado e mouse"],
    // What buttons do.
    ["Select", "Choisir", "Elegir", "Escolher"],
    ["Change", "Modifier", "Cambiar", "Mudar"],
    ["Default", "Par défaut", "Predeterminado", "Padrão"],
    ["All as at first", "Tout comme au début", "Todo como al principio", "Tudo como no início"],
    ["Every key and mouse button as it was at first.", "Chaque touche et bouton de la souris comme au début.", "Cada tecla y botón del ratón como al principio.", "Cada tecla e botão do mouse como no início."],
    ["Every button as it was at first: as on the PS4.", "Chaque bouton comme au début : comme sur PS4.", "Cada botón como al principio: como en la PS4.", "Cada botão como no início: como no PS4."],
    ["Back", "Retour", "Volver", "Voltar"],
    ["Press a key", "Appuyez sur une touche", "Presiona una tecla", "Pressione uma tecla"],
    ["Press a button", "Appuyez sur un bouton", "Presiona un botón", "Pressione um botão"],
    // Saves.
    ["Folder", "Dossier", "Carpeta", "Pasta"],
    ["Backups kept", "Copies gardées", "Copias conservadas", "Cópias mantidas"],
    ["Saves", "Sauvegardes", "Partidas guardadas", "Jogos salvos"],
    ["Where they lie, backups made by themselves, and saves from elsewhere.", "Où elles se trouvent, les copies automatiques, et les sauvegardes d'ailleurs.", "Dónde están, las copias automáticas y las partidas de otros lugares.", "Onde ficam, as cópias automáticas e os jogos salvos de outros lugares."],
    ["Bring back a backup", "Reprendre une copie", "Recuperar una copia", "Recuperar uma cópia"],
    ["Copies of all your saves, made at each start and while you play.", "Des copies de toutes vos sauvegardes, faites à chaque démarrage et pendant le jeu.", "Copias de todas tus partidas, hechas en cada inicio y mientras juegas.", "Cópias de todos os seus jogos salvos, feitas a cada início e enquanto você joga."],
    ["Import a save", "Importer une sauvegarde", "Importar una partida", "Importar um jogo salvo"],
    ["Saves from a PS4 or elsewhere, once they are decrypted: put their folders into saves-import, beside the port's settings.", "Des sauvegardes d'une PS4 ou d'un émulateur, une fois déchiffrées : placez leurs dossiers dans saves-import, à côté des réglages du portage.", "Partidas de una PS4 o de un emulador, ya descifradas: pon sus carpetas en saves-import, junto a los ajustes del port.", "Jogos salvos de um PS4 ou emulador, já descriptografados: coloque as pastas em saves-import, ao lado dos ajustes do port."],
    ["There are no backups yet.", "Il n'y a pas encore de copie.", "Todavía no hay copias.", "Ainda não há cópias."],
    ["There is no save in the folder saves-import, beside the port's settings.", "Il n'y a pas de sauvegarde dans le dossier saves-import, à côté des réglages du portage.", "No hay ninguna partida en la carpeta saves-import, junto a los ajustes del port.", "Não há jogo salvo na pasta saves-import, ao lado dos ajustes do port."],
    ["Bring back these saves?", "Reprendre ces sauvegardes ?", "¿Recuperar estas partidas?", "Recuperar estes jogos salvos?"],
    ["Your saves of now are backed up first, then these take their place:", "Vos sauvegardes actuelles sont d'abord copiées, puis celles-ci prennent leur place :", "Primero se copian tus partidas actuales y luego estas ocupan su lugar:", "Primeiro seus jogos salvos atuais são copiados, depois estes tomam o lugar deles:"],
    ["These saves are back:", "Ces sauvegardes sont de retour :", "Estas partidas están de vuelta:", "Estes jogos salvos estão de volta:"],
    ["This save can be loaded now:", "Cette sauvegarde peut être chargée :", "Esta partida ya se puede cargar:", "Este jogo salvo já pode ser carregado:"],
    ["That didn't work. Nothing was changed.", "Cela n'a pas marché. Rien n'a été changé.", "Eso no funcionó. No se cambió nada.", "Isso não funcionou. Nada foi alterado."],
    ["It isn't a save of this game, or it is still encrypted.", "Ce n'est pas une sauvegarde de ce jeu, ou elle est encore chiffrée.", "No es una partida de este juego, o todavía está cifrada.", "Não é um jogo salvo deste jogo, ou ainda está criptografado."],
    ["All ten places for saves are taken.", "Les dix emplacements de sauvegarde sont pris.", "Los diez lugares para partidas están ocupados.", "Os dez lugares para jogos salvos estão ocupados."],
    ["The port's", "Celui du portage", "La del port", "A do port"],
    ["The system's folder for saves", "Le dossier de sauvegardes du système", "La carpeta de partidas del sistema", "A pasta de jogos salvos do sistema"],
    ["Save Game", "Sauvegarder", "Guardar juego", "Salvar jogo"],
    ["Load Game", "Charger une partie", "Cargar juego", "Carregar jogo"],
    ["Delete a Save", "Supprimer une sauvegarde", "Borrar una partida", "Apagar um jogo salvo"],
    ["New save", "Nouvelle sauvegarde", "Partida nueva", "Novo jogo salvo"],
    ["Keeps the saves that are there.", "Garde les sauvegardes existantes.", "Conserva las partidas que ya existen.", "Mantém os jogos salvos existentes."],
    ["Written by the game itself at a checkpoint.", "Écrite par le jeu à un point de contrôle.", "Guardada por el juego en un punto de control.", "Salvo pelo próprio jogo em um ponto de controle."],
    ["Written by you.", "Écrite par vous.", "Guardada por ti.", "Salvo por você."],
    ["Yes", "Oui", "Sí", "Sim"],
    ["No", "Non", "No", "Não"],
    ["OK", "OK", "OK", "OK"],
    ["There is no save.", "Il n'y a pas de sauvegarde.", "No hay partidas guardadas.", "Não há jogo salvo."],
    ["Is this the one?", "Est-ce la bonne ?", "¿Es esta?", "É este?"],
    ["There is a save in this place already. Write over it?", "Il y a déjà une sauvegarde à cet endroit. L'écraser ?", "Ya hay una partida en este lugar. ¿Sobrescribirla?", "Já existe um jogo salvo aqui. Substituir?"],
    ["There is not enough room on the disk for the save.", "Il n'y a pas assez de place sur le disque pour la sauvegarde.", "No hay suficiente espacio en el disco para la partida.", "Não há espaço suficiente no disco para o jogo salvo."],
    ["This save is broken and can't be read.", "Cette sauvegarde est endommagée et ne peut pas être lue.", "Esta partida está dañada y no se puede leer.", "Este jogo salvo está danificado e não pode ser lido."],
    ["Something went wrong with the saves.", "Un problème est survenu avec les sauvegardes.", "Hubo un problema con las partidas guardadas.", "Houve um problema com os jogos salvos."],
    ["Trophies", "Trophées", "Trofeos", "Troféus"],
    ["Those you have earned, and what the others ask for.", "Ceux que vous avez obtenus, et ce que demandent les autres.", "Los que obtuviste y lo que piden los demás.", "Os que você conquistou e o que os outros pedem."],
    ["Hidden trophy", "Trophée caché", "Trofeo oculto", "Troféu oculto"],
    ["It tells of the story, and shows once you have earned it.", "Il parle de l'histoire et s'affiche une fois obtenu.", "Habla de la historia y se muestra cuando lo obtienes.", "Ele fala da história e aparece quando você o conquista."],
    ["Trophy earned", "Trophée obtenu", "Trofeo obtenido", "Troféu obtido"],
    ["{} of {}", "{} sur {}", "{} de {}", "{} de {}"],
    // How the game's program ended, and the player's copy of it.
    ["The game was closed.", "Le jeu a été fermé.", "El juego se cerró.", "O jogo foi fechado."],
    ["The game was started with a launch option it doesn't know.", "Le jeu a été lancé avec une option qu'il ne connaît pas.", "El juego se inició con una opción que no conoce.", "O jogo foi iniciado com uma opção que não conhece."],
    ["Take your own launch options out and start it again.", "Retirez vos propres options de lancement et relancez-le.", "Quita tus propias opciones de inicio e inícialo de nuevo.", "Tire suas próprias opções de início e inicie de novo."],
    ["The graphics card stopped working for the game.", "La carte graphique a cessé de travailler pour le jeu.", "La tarjeta gráfica dejó de funcionar para el juego.", "A placa de vídeo parou de funcionar para o jogo."],
    ["Usually its driver was reset, or an overclock is too much. Update the graphics driver, undo any overclock, and try lower settings.", "En général son pilote a été réinitialisé, ou un overclocking est excessif. Mettez à jour le pilote graphique, annulez tout overclocking et essayez des réglages plus bas.", "Por lo general se reinició su controlador, o hay demasiado overclock. Actualiza el controlador gráfico, quita cualquier overclock y prueba ajustes más bajos.", "Em geral o driver foi reiniciado, ou há overclock demais. Atualize o driver de vídeo, desfaça qualquer overclock e tente ajustes mais baixos."],
    ["The game is running already.", "Le jeu est déjà lancé.", "El juego ya está en marcha.", "O jogo já está aberto."],
    ["Look for its window on the taskbar. If there is none, end it in the task manager.", "Cherchez sa fenêtre dans la barre des tâches. S'il n'y en a pas, arrêtez-le dans le gestionnaire des tâches.", "Busca su ventana en la barra de tareas. Si no hay ninguna, termínalo en el administrador de tareas.", "Procure a janela na barra de tarefas. Se não houver, encerre-o no gerenciador de tarefas."],
    ["The game's files weren't found.", "Les fichiers du jeu n'ont pas été trouvés.", "No se encontraron los archivos del juego.", "Os arquivos do jogo não foram encontrados."],
    ["Choose the folder of your game again.", "Choisissez à nouveau le dossier de votre jeu.", "Elige de nuevo la carpeta de tu juego.", "Escolha de novo a pasta do seu jogo."],
    ["The game's files can't be used.", "Les fichiers du jeu sont inutilisables.", "Los archivos del juego no se pueden usar.", "Os arquivos do jogo não podem ser usados."],
    ["Some may be missing, damaged or still encrypted. Check the game's files to see which.", "Certains manquent peut-être, sont endommagés ou encore chiffrés. Vérifiez les fichiers du jeu pour voir lesquels.", "Puede que falten algunos, estén dañados o sigan cifrados. Revisa los archivos del juego para ver cuáles.", "Alguns podem faltar, estar danificados ou ainda criptografados. Verifique os arquivos do jogo para ver quais."],
    ["This is another version of the game than the port is for.", "C'est une autre version du jeu que celle de ce portage.", "Esta es otra versión del juego, no la de este port.", "Esta é outra versão do jogo, não a deste port."],
    ["It needs the American version, CUSA00575, with its update 1.04.", "Il faut la version américaine, CUSA00575, avec sa mise à jour 1.04.", "Necesita la versión estadounidense, CUSA00575, con su actualización 1.04.", "É preciso a versão americana, CUSA00575, com a atualização 1.04."],
    ["No graphics card here can do what the game needs.", "Aucune carte graphique ici ne peut faire ce que le jeu demande.", "Ninguna tarjeta gráfica aquí puede hacer lo que el juego necesita.", "Nenhuma placa de vídeo aqui consegue fazer o que o jogo precisa."],
    ["It needs Vulkan 1.3. Update the graphics driver; a card from about 2016 on should do.", "Il faut Vulkan 1.3. Mettez à jour le pilote graphique ; une carte d'environ 2016 ou plus récente devrait suffire.", "Necesita Vulkan 1.3. Actualiza el controlador gráfico; una tarjeta de más o menos 2016 en adelante debería servir.", "É preciso Vulkan 1.3. Atualize o driver de vídeo; uma placa de mais ou menos 2016 em diante deve servir."],
    ["The game can't write its own folder.", "Le jeu ne peut pas écrire dans son propre dossier.", "El juego no puede escribir en su propia carpeta.", "O jogo não consegue gravar na própria pasta."],
    ["The disk may be full, or the folder write-protected.", "Le disque est peut-être plein, ou le dossier protégé en écriture.", "Puede que el disco esté lleno o la carpeta protegida contra escritura.", "O disco pode estar cheio, ou a pasta protegida contra gravação."],
    ["There is no room for the game in this PC's memory, or another program is in the way.", "Il n'y a pas de place pour le jeu dans la mémoire de ce PC, ou un autre programme gêne.", "No hay lugar para el juego en la memoria de esta PC, u otro programa estorba.", "Não há espaço para o jogo na memória deste PC, ou outro programa está atrapalhando."],
    ["Close other programs, overlays and recording tools and start it again.", "Fermez les autres programmes, superpositions et outils d'enregistrement et relancez-le.", "Cierra otros programas, superposiciones y herramientas de grabación e inícialo de nuevo.", "Feche outros programas, sobreposições e ferramentas de gravação e inicie de novo."],
    ["This PC's processor is too old for the game.", "Le processeur de ce PC est trop ancien pour le jeu.", "El procesador de esta PC es demasiado antiguo para el juego.", "O processador deste PC é antigo demais para o jogo."],
    ["It needs AVX, which processors have had since about 2011.", "Il faut AVX, que les processeurs ont depuis 2011 environ.", "Necesita AVX, que los procesadores tienen desde más o menos 2011.", "É preciso AVX, que os processadores têm desde mais ou menos 2011."],
    ["The game crashed.", "Le jeu a planté.", "El juego falló.", "O jogo travou."],
    ["Start it again. If it happens again at the same place, try safe mode; the log says more.", "Relancez-le. Si cela se reproduit au même endroit, essayez le mode sans échec ; le journal en dit plus.", "Inícialo de nuevo. Si vuelve a pasar en el mismo lugar, prueba el modo seguro; el registro dice más.", "Inicie de novo. Se acontecer outra vez no mesmo lugar, tente o modo de segurança; o registro diz mais."],
    ["The game stopped because of a fault it noticed itself.", "Le jeu s'est arrêté à cause d'une erreur qu'il a remarquée lui-même.", "El juego se detuvo por un error que notó él mismo.", "O jogo parou por causa de um erro que ele mesmo notou."],
    ["Start it again. If it happens again, the log says more.", "Relancez-le. Si cela se reproduit, le journal en dit plus.", "Inícialo de nuevo. Si vuelve a pasar, el registro dice más.", "Inicie de novo. Se acontecer outra vez, o registro diz mais."],
    ["The game didn't start.", "Le jeu n'a pas démarré.", "El juego no inició.", "O jogo não iniciou."],
    ["The log says why.", "Le journal dit pourquoi.", "El registro dice por qué.", "O registro diz por quê."],
    ["The game was ended from outside.", "Le jeu a été arrêté de l'extérieur.", "El juego se terminó desde afuera.", "O jogo foi encerrado de fora."],
    ["If it had stopped answering, try safe mode; the log says more.", "S'il ne répondait plus, essayez le mode sans échec ; le journal en dit plus.", "Si había dejado de responder, prueba el modo seguro; el registro dice más.", "Se ele tinha parado de responder, tente o modo de segurança; o registro diz mais."],
    ["The PC has no memory left for the game.", "Le PC n'a plus de mémoire pour le jeu.", "Al PC no le queda memoria para el juego.", "O PC não tem mais memória para o jogo."],
    ["Close other programs and start it again. If Windows' page file is turned off or small, let Windows manage its size.", "Fermez d'autres programmes et relancez-le. Si le fichier d'échange de Windows est désactivé ou petit, laissez Windows gérer sa taille.", "Cierra otros programas y vuelve a iniciarlo. Si el archivo de paginación de Windows está desactivado o es pequeño, deja que Windows administre su tamaño.", "Feche outros programas e inicie-o de novo. Se o arquivo de paginação do Windows estiver desativado ou for pequeno, deixe o Windows gerenciar o tamanho dele."],
    ["The game ended unexpectedly.", "Le jeu s'est arrêté de façon inattendue.", "El juego terminó de forma inesperada.", "O jogo terminou de forma inesperada."],
    ["right", "bon", "bien", "certo"],
    ["bytes", "octets", "bytes", "bytes"],
    ["MB", "Mo", "MB", "MB"],
    ["GB", "Go", "GB", "GB"],
    ["all there", "tout est là", "está todo", "tudo lá"],
    ["undamaged", "intact", "sin daños", "intacto"],
    ["incomplete", "incomplet", "incompleto", "incompleto"],
    ["damaged", "endommagé", "dañado", "danificado"],
    ["not found", "introuvable", "no encontrado", "não encontrado"],
    ["another game", "un autre jeu", "otro juego", "outro jogo"],
    ["without its update", "sans sa mise à jour", "sin su actualización", "sem a atualização"],
    ["other version", "autre version", "otra versión", "outra versão"],
    ["not known", "inconnu", "desconocido", "desconhecido"],
    ["can't be used", "inutilisable", "no se puede usar", "não pode ser usado"],
    ["The game", "Le jeu", "El juego", "O jogo"],
    ["Its program", "Son programme", "Su programa", "Seu programa"],
    ["City, people and sound", "Ville, personnages et son", "Ciudad, personajes y sonido", "Cidade, personagens e som"],
    ["Movies", "Vidéos", "Videos", "Vídeos"],
    ["Voices, texts and the rest", "Voix, textes et le reste", "Voces, textos y el resto", "Vozes, textos e o resto"],
    ["No folder is chosen yet.", "Aucun dossier n'est encore choisi.", "Todavía no se eligió ninguna carpeta.", "Nenhuma pasta foi escolhida ainda."],
    ["There is no game in this folder: neither in it nor in a folder in it is an eboot.bin.", "Il n'y a pas de jeu dans ce dossier : ni lui ni un dossier à l'intérieur n'a d'eboot.bin.", "No hay ningún juego en esta carpeta: ni en ella ni en una carpeta dentro hay un eboot.bin.", "Não há jogo nesta pasta: nem nela nem em uma pasta dentro dela há um eboot.bin."],
    ["It can't be read ({}).", "Impossible de le lire ({}).", "No se puede leer ({}).", "Não pode ser lido ({})."],
    ["This isn't a PS4 program.", "Ce n'est pas un programme PS4.", "Esto no es un programa de PS4.", "Isto não é um programa de PS4."],
    ["It is still encrypted. Decrypt your dump with your own tools first.", "Il est encore chiffré. Déchiffrez d'abord votre copie avec vos propres outils.", "Todavía está cifrado. Primero descifra tu copia con tus propias herramientas.", "Ainda está criptografado. Primeiro descriptografe sua cópia com as suas próprias ferramentas."],
    ["It isn't whole. Copy it again.", "Il n'est pas entier. Copiez-le à nouveau.", "No está entero. Cópialo de nuevo.", "Não está inteiro. Copie de novo."],
    ["inFAMOUS First Light, {}, version {}: the one this port is for.", "inFAMOUS First Light, {}, version {} : celle de ce portage.", "inFAMOUS First Light, {}, versión {}: la de este port.", "inFAMOUS First Light, {}, versão {}: a deste port."],
    ["This is {} ({}). The port needs the American version of inFAMOUS First Light, {}.", "C'est {} ({}). Il faut la version américaine d'inFAMOUS First Light, {}.", "Este es {} ({}). El port necesita la versión estadounidense de inFAMOUS First Light, {}.", "Este é {} ({}). O port precisa da versão americana de inFAMOUS First Light, {}."],
    ["This is the game without its update. The port needs both: put the update's folder ({}) beside the game's.", "C'est le jeu sans sa mise à jour. Il faut les deux : mettez le dossier de la mise à jour ({}) à côté de celui du jeu.", "Este es el juego sin su actualización. El port necesita ambos: pon la carpeta de la actualización ({}) junto a la del juego.", "Este é o jogo sem a atualização. O port precisa dos dois: ponha a pasta da atualização ({}) ao lado da do jogo."],
    ["This is version {}. The port needs the game with its update {}.", "C'est la version {}. Il faut le jeu avec sa mise à jour {}.", "Esta es la versión {}. El port necesita el juego con su actualización {}.", "Esta é a versão {}. O port precisa do jogo com a atualização {}."],
    ["What this is can't be told by its folder; the program below tells.", "Son dossier ne dit pas ce que c'est ; le programme ci-dessous le dit.", "Su carpeta no dice qué es; el programa de abajo lo dice.", "A pasta não diz o que é; o programa abaixo diz."],
    ["Decrypted, and the version this port is for.", "Déchiffré, et de la version de ce portage.", "Descifrado, y de la versión de este port.", "Descriptografado, e da versão deste port."],
    ["It is decrypted, but not the program of version {}, or it was changed (a cheat or a patch).", "Il est déchiffré, mais ce n'est pas le programme de la version {}, ou il a été modifié (triche ou correctif).", "Está descifrado, pero no es el programa de la versión {}, o fue modificado (un truco o un parche).", "Está descriptografado, mas não é o programa da versão {}, ou foi modificado (uma trapaça ou um patch)."],
    ["and {} more", "et {} autres", "y {} más", "e mais {}"],
    ["Your dump isn't complete. {} of {} files are missing:", "Votre copie n'est pas complète. Il manque {} fichiers sur {} :", "Tu copia no está completa. Faltan {} de {} archivos:", "Sua cópia não está completa. Faltam {} de {} arquivos:"],
    ["These aren't as long as they should be. Copy them again:", "Ceux-ci n'ont pas la bonne taille. Copiez-les à nouveau :", "Estos no tienen el tamaño que deberían. Cópialos de nuevo:", "Estes não têm o tamanho que deveriam. Copie-os de novo:"],
    ["These are as long as they should be, but not the same. Copy them again:", "Ceux-ci ont la bonne taille, mais un autre contenu. Copiez-les à nouveau :", "Estos tienen el tamaño correcto, pero no son iguales. Cópialos de nuevo:", "Estes têm o tamanho certo, mas não são iguais. Copie-os de novo:"],
    ["{} files, {}, read whole: every byte is right.", "{} fichiers, {}, lus en entier : chaque octet est bon.", "{} archivos, {}, leídos enteros: cada byte está bien.", "{} arquivos, {}, lidos por inteiro: cada byte está certo."],
    ["{} files, {}, each as long as it should be.", "{} fichiers, {}, chacun de la bonne taille.", "{} archivos, {}, cada uno del tamaño correcto.", "{} arquivos, {}, cada um do tamanho certo."],
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_is_there_in_every_language() {
        for w in WORDS {
            assert!(w.iter().all(|t| !t.is_empty()) && WORDS.iter().filter(|o| o[0] == w[0]).count() == 1, "{}", w[0]);
            // (A sentence is one in every language.)
            assert!(w.iter().all(|t| t.ends_with(['.', '?', '!']) == w[0].ends_with(['.', '?', '!'])), "{}", w[0]);
        }
        let has = |t: &str| WORDS.iter().any(|w| w[0] == t);
        for s in crate::list::all() {
            assert!(has(s.label), "{}", s.label);
            let control = s.key.starts_with("keys.") || s.key.starts_with("controller.");
            assert!(if control { has(s.help) } else { HELP.iter().any(|h| h.0 == s.key && h.1.iter().all(|t| !t.is_empty())) }, "{}: {}", s.key, s.help);
        }
    }
}
