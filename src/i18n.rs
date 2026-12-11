//! Seven languages, chosen once at start: Spanish, English, German, French, Portuguese, Italian
//! and Turkish.
//!
//! The interface is written in Spanish first (the two people building it speak it), then English,
//! and the rest follow. Nothing here uses an emoji: every icon in the window is drawn with lines and
//! shapes by the interface itself.

use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Es,
    En,
    De,
    Fr,
    Pt,
    It,
    Tr,
}

pub const ALL: [Lang; 7] = [Lang::Es, Lang::En, Lang::De, Lang::Fr, Lang::Pt, Lang::It, Lang::Tr];

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::Pt => "pt",
            Lang::It => "it",
            Lang::Tr => "tr",
        }
    }

    /// The name of the language in that language, as a menu shows it.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Es => "Español",
            Lang::En => "English",
            Lang::De => "Deutsch",
            Lang::Fr => "Français",
            Lang::Pt => "Português",
            Lang::It => "Italiano",
            Lang::Tr => "Türkçe",
        }
    }

    pub fn from_code(s: &str) -> Option<Lang> {
        let head: String = s.chars().take(2).collect::<String>().to_ascii_lowercase();
        ALL.into_iter().find(|l| l.code() == head)
    }

    /// `RUSTCOPY_LANG` wins, then the system's own answer, then English.
    pub fn detect() -> Lang {
        if let Ok(v) = std::env::var("RUSTCOPY_LANG") {
            if let Some(l) = Lang::from_code(&v) {
                return l;
            }
        }
        if let Some(l) = from_env() {
            return l;
        }
        if let Some(l) = from_system() {
            return l;
        }
        Lang::En
    }
}

fn from_env() -> Option<Lang> {
    for key in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(key) {
            if let Some(l) = Lang::from_code(&v) {
                return Some(l);
            }
        }
    }
    None
}

/// Windows keeps its display language in the user's settings, not in the environment.
#[cfg(windows)]
fn from_system() -> Option<Lang> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // The low ten bits are the primary language; the rest is the region.
    let langid = unsafe { GetUserDefaultUILanguage() } as u32 & 0x3ff;
    Some(match langid {
        0x0a => Lang::Es,
        0x09 => Lang::En,
        0x07 => Lang::De,
        0x0c => Lang::Fr,
        0x16 => Lang::Pt,
        0x10 => Lang::It,
        0x1f => Lang::Tr,
        _ => return None,
    })
}

#[cfg(not(windows))]
fn from_system() -> Option<Lang> {
    None
}

/// One text in every language. Order: es, en, de, fr, pt, it, tr.
macro_rules! texts {
    ($($key:ident = [$es:expr, $en:expr, $de:expr, $fr:expr, $pt:expr, $it:expr, $tr:expr];)*) => {
        #[derive(Clone, Copy, Debug)]
        pub enum Key { $($key),* }
        impl Key {
            pub fn text(self, lang: Lang) -> &'static str {
                let row: [&'static str; 7] = match self {
                    $(Key::$key => [$es, $en, $de, $fr, $pt, $it, $tr]),*
                };
                row[lang as usize]
            }
            pub fn all() -> Vec<Key> { vec![$(Key::$key),*] }
        }
    };
}

texts! {
    AppName = ["RustCopy", "RustCopy", "RustCopy", "RustCopy", "RustCopy", "RustCopy", "RustCopy"];
    // Instalacion y menu contextual del Explorador (texto que se escribe en el registro).
    MenuCopy = [
        "Copiar con RustCopy",
        "Copy with RustCopy",
        "Mit RustCopy kopieren",
        "Copier avec RustCopy",
        "Copiar com RustCopy",
        "Copia con RustCopy",
        "RustCopy ile kopyala"];
    MenuPaste = [
        "Pegar con RustCopy",
        "Paste with RustCopy",
        "Mit RustCopy einfuegen",
        "Coller avec RustCopy",
        "Colar com RustCopy",
        "Incolla con RustCopy",
        "RustCopy ile yapistir"];
    Install = [
        "Instalar en el sistema",
        "Install on the system",
        "Im System installieren",
        "Installer sur le systeme",
        "Instalar no sistema",
        "Installa nel sistema",
        "Sisteme kur"];
    Uninstall = [
        "Desinstalar",
        "Uninstall",
        "Deinstallieren",
        "Desinstaller",
        "Desinstalar",
        "Disinstalla",
        "Kaldir"];
    InstallLocation = [
        "Ubicacion de instalacion",
        "Installation location",
        "Installationsort",
        "Emplacement d'installation",
        "Local de instalacao",
        "Percorso di installazione",
        "Kurulum konumu"];
    Browse = ["Examinar", "Browse", "Durchsuchen", "Parcourir", "Procurar", "Sfoglia", "Gozat"];
    CreateDesktop = [
        "Crear acceso directo en el escritorio",
        "Create a desktop shortcut",
        "Desktop-Verknuepfung erstellen",
        "Creer un raccourci sur le bureau",
        "Criar atalho no ambiente de trabalho",
        "Crea collegamento sul desktop",
        "Masaustu kisayolu olustur"];
    InstallProgress = [
        "Instalando RustCopy...",
        "Installing RustCopy...",
        "RustCopy wird installiert...",
        "Installation de RustCopy...",
        "Instalando RustCopy...",
        "Installazione di RustCopy...",
        "RustCopy yukleniyor..."];
    Installed = ["Instalado", "Installed", "Installiert", "Installé", "Instalado", "Installato", "Kuruldu"];
    InstallDone = [
        "Instalado: menu contextual, Enviar a y accesos directos",
        "Installed: context menu, Send to and shortcuts",
        "Installiert: Kontextmenue, Senden an und Verknuepfungen",
        "Installe : menu contextuel, Envoyer vers et raccourcis",
        "Instalado: menu de contexto, Enviar para e atalhos",
        "Installato: menu contestuale, Invia a e collegamenti",
        "Kuruldu: sag tik menusu, Gonder ve kisayollar"];
    UninstallDone = [
        "Desinstalado. La carpeta se borra al cerrar",
        "Uninstalled. The folder is removed when this closes",
        "Deinstalliert. Der Ordner wird beim Schliessen geloescht",
        "Desinstalle. Le dossier est supprime a la fermeture",
        "Desinstalado. A pasta e apagada ao fechar",
        "Disinstallato. La cartella viene rimossa alla chiusura",
        "Kaldirildi. Klasor kapaninca silinir"];
    Queued = [
        "en la cola",
        "queued",
        "in der Warteschlange",
        "en attente",
        "na fila",
        "in coda",
        "kuyrukta"];
    Tagline = [
        "Copiar y mover sin esperas",
        "Copy and move without waiting",
        "Kopieren und verschieben ohne Warten",
        "Copier et déplacer sans attendre",
        "Copiar e mover sem esperar",
        "Copiare e spostare senza attese",
        "Beklemeden kopyala ve taşı"];
    Sources = ["Origen", "Sources", "Quellen", "Sources", "Origens", "Sorgenti", "Kaynaklar"];
    Destination = ["Destino", "Destination", "Ziel", "Destination", "Destino", "Destinazione", "Hedef"];
    Transfer = ["Transferir", "Transfer", "Übertragen", "Transférer", "Transferir", "Trasferisci", "Aktar"];
    Explorer = ["Explorador", "Explorer", "Datei-Explorer", "Explorateur", "Explorador", "Esplora file", "Dosya gezgini"];
    ThisPC = ["Este equipo", "This PC", "Dieser PC", "Ce PC", "Este computador", "Questo PC", "Bu bilgisayar"];
    Refresh = ["Actualizar", "Refresh", "Aktualisieren", "Actualiser", "Atualizar", "Aggiorna", "Yenile"];
    Up = ["Arriba", "Up", "Nach oben", "Monter", "Acima", "Su", "Yukarı"];
    SearchFiles = ["Buscar archivos", "Search files", "Dateien suchen", "Rechercher des fichiers", "Pesquisar arquivos", "Cerca file", "Dosyaları ara"];
    AddSelection = ["Añadir a la transferencia", "Add to transfer", "Zur Übertragung hinzufügen", "Ajouter au transfert", "Adicionar à transferência", "Aggiungi al trasferimento", "Aktarıma ekle"];
    SetDestination = ["Usar como destino", "Use as destination", "Als Ziel verwenden", "Utiliser comme destination", "Usar como destino", "Usa come destinazione", "Hedef olarak kullan"];
    NewFolder = ["Nueva carpeta", "New folder", "Neuer Ordner", "Nouveau dossier", "Nova pasta", "Nuova cartella", "Yeni klasör"];
    FreeSpace = ["libres", "free", "frei", "libres", "livres", "liberi", "boş"];
    Name = ["Nombre", "Name", "Name", "Nom", "Nome", "Nome", "Ad"];
    SizeModified = ["Tamaño · Modificado", "Size · Modified", "Größe · Geändert", "Taille · Modifié", "Tamanho · Modificado", "Dimensione · Modificato", "Boyut · Değiştirilme"];
    Selected = ["seleccionados", "selected", "ausgewählt", "sélectionnés", "selecionados", "selezionati", "seçili"];
    Folder = ["Carpeta", "Folder", "Ordner", "Dossier", "Pasta", "Cartella", "Klasör"];
    OpenFolder = ["Abrir carpeta", "Open folder", "Ordner öffnen", "Ouvrir le dossier", "Abrir pasta", "Apri cartella", "Klasörü aç"];
    Now = ["ahora", "now", "jetzt", "maintenant", "agora", "ora", "şimdi"];
    MinutesShort = ["min", "min", "Min.", "min", "min", "min", "dk"];
    HoursShort = ["h", "h", "Std.", "h", "h", "h", "sa"];
    DaysShort = ["d", "d", "Tg.", "j", "d", "g", "g"];
    Favorites = ["Favoritos", "Favorites", "Favoriten", "Favoris", "Favoritos", "Preferiti", "Favoriler"];
    AddFavorite = ["Guardar en favoritos", "Add to favorites", "Zu Favoriten", "Ajouter aux favoris", "Adicionar aos favoritos", "Aggiungi ai preferiti", "Favorilere ekle"];
    AllItems = ["Todo", "All", "Alle", "Tout", "Tudo", "Tutti", "Tümü"];
    FilesOnly = ["Archivos", "Files", "Dateien", "Fichiers", "Arquivos", "File", "Dosyalar"];
    FoldersOnly = ["Carpetas", "Folders", "Ordner", "Dossiers", "Pastas", "Cartelle", "Klasörler"];
    SortBy = ["Ordenar", "Sort", "Sortieren", "Trier", "Ordenar", "Ordina", "Sırala"];
    SortName = ["Nombre", "Name", "Name", "Nom", "Nome", "Nome", "Ad"];
    SortSize = ["Tamaño", "Size", "Größe", "Taille", "Tamanho", "Dimensione", "Boyut"];
    SortModified = ["Fecha de modificación", "Date modified", "Änderungsdatum", "Date de modification", "Data de modificação", "Data modifica", "Değiştirilme tarihi"];
    OpenItem = ["Abrir", "Open", "Öffnen", "Ouvrir", "Abrir", "Apri", "Aç"];
    Back = ["Atrás", "Back", "Zurück", "Retour", "Voltar", "Indietro", "Geri"];
    Forward = ["Adelante", "Forward", "Vorwärts", "Suivant", "Avançar", "Avanti", "İleri"];
    CopyPath = ["Copiar ruta", "Copy path", "Pfad kopieren", "Copier le chemin", "Copiar caminho", "Copia percorso", "Yolu kopyala"];
    Rename = ["Cambiar nombre", "Rename", "Umbenennen", "Renommer", "Renomear", "Rinomina", "Yeniden adlandır"];
    Apply = ["Aplicar", "Apply", "Übernehmen", "Appliquer", "Aplicar", "Applica", "Uygula"];
    SetupCompleteTitle = ["RustCopy está listo", "RustCopy is ready", "RustCopy ist bereit", "RustCopy est prêt", "RustCopy está pronto", "RustCopy è pronto", "RustCopy hazır"];
    SetupCompleteBody = ["La instalación terminó correctamente.", "Installation completed successfully.", "Die Installation wurde erfolgreich abgeschlossen.", "L’installation s’est terminée avec succès.", "A instalação foi concluída com sucesso.", "Installazione completata correttamente.", "Kurulum başarıyla tamamlandı."];
    SetupAdminNotice = ["Al abrir RustCopy, Windows puede pedir confirmación de administrador para permitir operaciones en carpetas protegidas.", "When RustCopy opens, Windows may ask for administrator approval to work in protected folders.", "Beim Start kann Windows eine Administratorbestätigung für geschützte Ordner anfordern.", "Au démarrage, Windows peut demander une autorisation administrateur pour les dossiers protégés.", "Ao iniciar, o Windows pode pedir autorização de administrador para pastas protegidas.", "All’avvio, Windows può chiedere l’autorizzazione amministratore per le cartelle protette.", "Başlatıldığında Windows, korumalı klasörler için yönetici onayı isteyebilir."];
    SetupDonationPrompt = ["RustCopy es gratuito. Si te resulta útil, puedes apoyar su desarrollo de forma voluntaria.", "RustCopy is free. If you find it useful, you can support its development voluntarily.", "RustCopy ist kostenlos. Wenn es hilfreich ist, kannst du die Entwicklung freiwillig unterstützen.", "RustCopy est gratuit. Si vous l’appréciez, vous pouvez soutenir son développement librement.", "O RustCopy é gratuito. Se for útil, pode apoiar voluntariamente o seu desenvolvimento.", "RustCopy è gratuito. Se ti è utile, puoi sostenere volontariamente il suo sviluppo.", "RustCopy ücretsizdir. Yararlı bulursanız geliştirilmesine gönüllü destek verebilirsiniz."];
    SupportStudio = ["Apoyar a Studio Lexair", "Support Studio Lexair", "Studio Lexair unterstützen", "Soutenir Studio Lexair", "Apoiar a Studio Lexair", "Sostieni Studio Lexair", "Studio Lexair’i destekle"];
    Preview = ["Vista previa", "Preview", "Vorschau", "Aperçu", "Pré-visualização", "Anteprima", "Önizleme"];
    AddFiles = ["Añadir archivos", "Add files", "Dateien hinzufügen", "Ajouter des fichiers", "Adicionar ficheiros", "Aggiungi file", "Dosya ekle"];
    AddFolder = ["Añadir carpeta", "Add folder", "Ordner hinzufügen", "Ajouter un dossier", "Adicionar pasta", "Aggiungi cartella", "Klasör ekle"];
    Remove = ["Quitar", "Remove", "Entfernen", "Retirer", "Remover", "Rimuovi", "Kaldır"];
    Clear = ["Vaciar", "Clear", "Leeren", "Vider", "Limpar", "Svuota", "Temizle"];
    Choose = ["Elegir", "Choose", "Wählen", "Choisir", "Escolher", "Scegli", "Seç"];
    DropHint = [
        "Arrastra aquí archivos o carpetas",
        "Drop files or folders here",
        "Dateien oder Ordner hierher ziehen",
        "Glissez des fichiers ou des dossiers ici",
        "Arraste ficheiros ou pastas para aqui",
        "Trascina qui file o cartelle",
        "Dosyaları veya klasörleri buraya bırakın"];
    Empty = [
        "Todavía no hay nada en la lista",
        "Nothing in the list yet",
        "Noch nichts in der Liste",
        "Rien dans la liste pour le moment",
        "Ainda não há nada na lista",
        "Ancora niente nella lista",
        "Listede henüz bir şey yok"];
    Options = ["Opciones", "Options", "Optionen", "Options", "Opções", "Opzioni", "Seçenekler"];
    Conflict = ["Si ya existe", "If it exists", "Wenn vorhanden", "Si déjà présent", "Se já existe", "Se esiste già", "Zaten varsa"];
    Understand = ["Preguntar", "Ask", "Fragen", "Demander", "Perguntar", "Chiedi", "Sor"];
    SelectAll = ["Reemplazar", "Replace", "Ersetzen", "Remplacer", "Substituir", "Sostituisci", "Değiştir"];
    SkipAll = ["Omitir", "Skip", "Überspringen", "Ignorer", "Ignorar", "Salta", "Atla"];
    KeepBoth = ["Conservar ambos", "Keep both", "Beide behalten", "Garder les deux", "Manter ambos", "Tieni entrambi", "İkisini de tut"];
    NewerOnly = ["Solo si es más nuevo", "Only if newer", "Nur wenn neuer", "Seulement si plus récent", "Só se for mais recente", "Solo se più recente", "Yalnızca daha yeniyse"];
    SmallerOnly = ["Solo si está incompleto", "Only if incomplete", "Nur wenn unvollständig", "Seulement si incomplet", "Só se incompleto", "Solo se incompleto", "Yalnızca eksikse"];
    Verify = ["Verificar", "Verify", "Prüfen", "Vérifier", "Verificar", "Verifica", "Doğrula"];
    VerifyNone = ["No", "No", "Nein", "Non", "Não", "No", "Hayır"];
    VerifyQuick = ["Tamaño y fecha", "Size and date", "Größe und Datum", "Taille et date", "Tamanho e data", "Dimensione e data", "Boyut ve tarih"];
    VerifyFull = ["Byte a byte", "Byte by byte", "Byte für Byte", "Octet par octet", "Byte a byte", "Byte per byte", "Bayt bayt"];
    Threads = ["A la vez", "At once", "Gleichzeitig", "En même temps", "Ao mesmo tempo", "Allo stesso tempo", "Aynı anda"];
    Limit = ["Límite de velocidad", "Speed limit", "Geschwindigkeit", "Limite de vitesse", "Limite de velocidade", "Limite di velocità", "Hız sınırı"];
    Journal = ["Reanudable si se corta", "Resumable if cut", "Fortsetzbar", "Reprenable", "Retomável", "Riprendibile", "Devam ettirilebilir"];
    Copy = ["Copiar", "Copy", "Kopieren", "Copier", "Copiar", "Copia", "Kopyala"];
    Move = ["Mover", "Move", "Verschieben", "Déplacer", "Mover", "Sposta", "Taşı"];
    Pause = ["Pausar", "Pause", "Pause", "Pause", "Pausar", "Pausa", "Duraklat"];
    Resume = ["Seguir", "Resume", "Fortsetzen", "Reprendre", "Retomar", "Riprendi", "Devam"];
    Cancel = ["Cancelar", "Cancel", "Abbrechen", "Annuler", "Cancelar", "Annulla", "İptal"];
    Stop = ["Cancelar", "Cancel", "Abbrechen", "Annuler", "Cancelar", "Annulla", "İptal"];
    Ready = ["Listo", "Ready", "Bereit", "Prêt", "Pronto", "Pronto", "Hazır"];
    Working = ["Copiando", "Copying", "Kopiere", "Copie", "A copiar", "Copia", "Kopyalanıyor"];
    Moving = ["Moviendo", "Moving", "Verschiebe", "Déplacement", "A mover", "Spostamento", "Taşınıyor"];
    Paused = ["En pausa", "Paused", "Pausiert", "En pause", "Em pausa", "In pausa", "Duraklatıldı"];
    FinishedOk = ["Terminado", "Finished", "Fertig", "Terminé", "Concluído", "Finito", "Bitti"];
    FinishedBad = ["Terminado con fallos", "Finished with failures", "Fertig mit Fehlern", "Terminé avec des erreurs", "Concluído com falhas", "Finito con errori", "Hatalarla bitti"];
    Cancelled = ["Cancelado", "Cancelled", "Abgebrochen", "Annulé", "Cancelado", "Annullato", "İptal edildi"];
    Files = ["archivos", "files", "Dateien", "fichiers", "ficheiros", "file", "dosya"];
    Speed = ["Velocidad", "Speed", "Tempo", "Vitesse", "Velocidade", "Velocità", "Hız"];
    Remaining = ["Queda", "Left", "Rest", "Reste", "Falta", "Resta", "Kalan"];
    Of = ["copiado", "copied", "kopiert", "copié", "copiado", "copiato", "kopyalandı"];
    NoDestination = ["Elige una carpeta de destino", "Pick a destination folder", "Zielordner wählen", "Choisissez un dossier de destination", "Escolha uma pasta de destino", "Scegli una cartella di destinazione", "Hedef klasör seçin"];
    NoSources = ["Añade algo a la lista", "Add something to the list", "Etwas zur Liste hinzufügen", "Ajoutez quelque chose à la liste", "Adicione algo à lista", "Aggiungi qualcosa alla lista", "Listeye bir şey ekleyin"];
    SameFolder = ["El destino no puede estar dentro del origen", "The destination cannot be inside a source", "Das Ziel darf nicht in der Quelle liegen", "La destination ne peut pas être dans la source", "O destino não pode estar dentro da origem", "La destinazione non può essere dentro l'origine", "Hedef kaynağın içinde olamaz"];
    FilesInList = ["Elementos en la lista", "Items in the list", "Elemente in der Liste", "Éléments dans la liste", "Itens na lista", "Elementi nella lista", "Listedeki öğeler"];
    Details = ["Detalle", "Details", "Details", "Détails", "Detalhe", "Dettagli", "Ayrıntı"];
    ShowDetails = ["Ver detalle", "Show details", "Details zeigen", "Voir les détails", "Ver detalhe", "Mostra dettagli", "Ayrıntıları göster"];
    RustyfilesFound = [
        "rustyfiles instalado: puede usar RustCopy como motor de copia",
        "rustyfiles found: it can use RustCopy as its copy engine",
        "rustyfiles gefunden: RustCopy kann seine Kopiermaschine sein",
        "rustyfiles trouvé : RustCopy peut être son moteur de copie",
        "rustyfiles encontrado: pode usar o RustCopy como motor de cópia",
        "rustyfiles trovato: può usare RustCopy come motore di copia",
        "rustyfiles bulundu: RustCopy'yi kopyalama motoru olarak kullanabilir"];
    RustyfilesHow = [
        "Copia esta ruta y úsala en su ajuste de programa externo",
        "Copy this path into its external program setting",
        "Diesen Pfad in die Einstellung für externe Programme eintragen",
        "Copiez ce chemin dans son réglage de programme externe",
        "Copie este caminho para a definição de programa externo",
        "Copia questo percorso nelle impostazioni del programma esterno",
        "Bu yolu harici program ayarına yapıştırın"];
    CheckUpdates = ["Buscar actualizaciones", "Check for updates", "Nach Updates suchen", "Vérifier les mises à jour", "Procurar atualizações", "Cerca aggiornamenti", "Güncellemeleri denetle"];
    UpToDate = ["Tienes la última versión", "You are up to date", "Sie sind aktuell", "Vous êtes à jour", "Está atualizado", "Sei aggiornato", "Güncelsiniz"];
    UpdateAvailable = ["Hay una versión nueva", "A newer version exists", "Eine neuere Version ist da", "Une version plus récente existe", "Existe uma versão mais recente", "Esiste una versione più recente", "Daha yeni bir sürüm var"];
    Checking = ["Comprobando", "Checking", "Prüfe", "Vérification", "A verificar", "Verifica", "Denetleniyor"];
    Language = ["Idioma", "Language", "Sprache", "Langue", "Idioma", "Lingua", "Dil"];
    OpenJournal = ["Carpeta del diario", "Journal folder", "Journal-Ordner", "Dossier du journal", "Pasta do diário", "Cartella del diario", "Günlük klasörü"];
    OpenDest = ["Abrir destino", "Open destination", "Ziel öffnen", "Ouvrir la destination", "Abrir destino", "Apri destinazione", "Hedefi aç"];
    Done = ["Hecho", "Done", "Fertig", "Fait", "Feito", "Fatto", "Tamam"];
}

/// `tr!(lang, Key)` reads better than `Key::Copy.text(lang)` in layout code.
#[macro_export]
macro_rules! tr {
    ($lang:expr, $key:ident) => {
        $crate::i18n::Key::$key.text($lang)
    };
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_exists_in_every_language() {
        for key in Key::all() {
            for lang in ALL {
                assert!(!key.text(lang).is_empty(), "{key:?} is empty in {lang:?}");
            }
        }
    }

    #[test]
    fn codes_round_trip() {
        for lang in ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("es_ES.UTF-8"), Some(Lang::Es));
        assert_eq!(Lang::from_code("pt-BR"), Some(Lang::Pt));
        assert_eq!(Lang::from_code("xx"), None);
    }

    #[test]
    fn the_environment_wins() {
        std::env::set_var("RUSTCOPY_LANG", "de");
        assert_eq!(Lang::detect(), Lang::De);
        std::env::remove_var("RUSTCOPY_LANG");
    }
}
