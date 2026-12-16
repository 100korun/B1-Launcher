//! Crash doctor: after the game exits with an error, reads its output, the
//! crash report and the JVM fatal error log, and explains in plain words
//! what went wrong and which mod is most likely to blame.
//!
//! Mods are matched to a stack trace by the jar name log4j prints next to a
//! frame (`~[sodium.jar:?]`), by Mixin handler names that carry the mod id
//! (`handler$zza000$sodium$onRender`), and by the packages each jar contains.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use super::mods::deps::{self, ModMeta};

/// Packages that belong to Java, Minecraft, the loader or common libraries
/// (often shaded into mods): a frame there says nothing about the culprit.
const SHARED_PACKAGES: &[&str] = &[
    "java.",
    "javax.",
    "jdk.",
    "sun.",
    "com.sun.",
    "kotlin.",
    "kotlinx.",
    "scala.",
    "com.google.",
    "org.apache.",
    "org.slf4j.",
    "org.lwjgl.",
    "io.netty.",
    "it.unimi.",
    "com.mojang.",
    "net.minecraft.",
    "net.minecraftforge.",
    "net.neoforged.",
    "cpw.mods.",
    "org.spongepowered.",
    "net.fabricmc.loader.",
    "org.quiltmc.loader.",
    "org.objectweb.",
    "com.llamalad7.",
    "org.joml.",
    "com.electronwill.",
    "org.jetbrains.",
    "org.intellij.",
    "com.fasterxml.",
    "org.yaml.",
];

/// Ids that are never "the mod to blame".
const NOT_MODS: &[&str] = &[
    "minecraft",
    "java",
    "fabricloader",
    "fabric-loader",
    "quilt_loader",
    "forge",
    "neoforge",
    "mixinextras",
];

/// Native libraries of graphics drivers (Windows and Linux).
const GPU_LIBRARIES: &[&str] = &[
    "atio6axx",
    "atioglxx",
    "atig6pxx",
    "atiumd",
    "amdxx",
    "amdvlk",
    "ig9icd",
    "ig7icd",
    "ig75icd",
    "ig8icd",
    "igxelpicd",
    "igdumd",
    "igd10",
    "nvoglv",
    "nvwgf2um",
    "libnvidia",
    "radeonsi",
    "iris_dri",
    "i965_dri",
    "swrast_dri",
    "opengl32",
];

/// Package depth used to tell jars apart (`me.jellysquid.mods.sodium`).
const MAX_PACKAGE_DEPTH: usize = 5;
/// Largest file read from disk (crash reports are small, JVM logs moderate).
const MAX_REPORT_BYTES: u64 = 2 * 1024 * 1024;
/// Suspects below this score are noise.
const MIN_SCORE: u32 = 4;
const MAX_SUSPECTS: usize = 3;

/// One installed mod jar as seen by the doctor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedMod {
    pub file_name: String,
    pub name: String,
    /// Own id first, then ids it provides; empty without metadata.
    pub ids: Vec<String>,
    /// Another installed mod depends on it: likely a library that only
    /// shows up in traces because the real culprit called it.
    pub library: bool,
}

/// What is known about the installed mods: ids, packages, Mixin configs.
#[derive(Debug, Default)]
pub struct ModIndex {
    pub mods: Vec<IndexedMod>,
    by_id: HashMap<String, usize>,
    by_package: HashMap<String, HashSet<usize>>,
    by_mixin_config: HashMap<String, usize>,
}

impl ModIndex {
    /// Reads every enabled jar in `mods_dir`. Blocking; unreadable jars are
    /// skipped.
    pub fn build(mods_dir: &Path) -> Self {
        let mut entries: Vec<_> = match std::fs::read_dir(mods_dir) {
            Ok(e) => e.flatten().collect(),
            Err(_) => return Self::default(),
        };
        entries.sort_by_key(|e| e.file_name());
        let mut jars = Vec::new();
        for entry in entries {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !file_name.to_ascii_lowercase().ends_with(".jar") || !entry.path().is_file() {
                continue;
            }
            let Ok(file) = std::fs::File::open(entry.path()) else {
                continue;
            };
            let Ok(mut zip) = zip::ZipArchive::new(std::io::BufReader::new(file)) else {
                continue;
            };
            let names: Vec<String> = zip
                .file_names()
                .filter_map(|n| n.ok().map(|n| n.into_owned()))
                .collect();
            let meta = deps::read_meta(&mut zip, file_name.clone());
            jars.push((file_name, meta, names));
        }
        Self::from_jars(jars)
    }

    /// `(file name, metadata, entry names)` of each jar.
    fn from_jars(jars: Vec<(String, Option<ModMeta>, Vec<String>)>) -> Self {
        let needed: HashSet<String> = jars
            .iter()
            .filter_map(|(_, meta, _)| meta.as_ref())
            .flat_map(|m| m.depends.iter().map(|d| d.id.clone()))
            .collect();
        let mut index = Self::default();
        for (i, (file_name, meta, names)) in jars.into_iter().enumerate() {
            let (name, ids) = match &meta {
                Some(m) => {
                    let mut ids = vec![m.id.clone()];
                    ids.extend(m.provides.iter().map(|(id, _)| id.clone()));
                    ids.dedup();
                    (m.name.clone(), ids)
                }
                None => (file_stem(&file_name), Vec::new()),
            };
            let library = ids.iter().any(|id| needed.contains(id));
            for name in &names {
                index_entry(&mut index, i, name);
            }
            index.mods.push(IndexedMod {
                file_name,
                name,
                ids,
                library,
            });
        }
        // Own ids win over ids another jar merely provides.
        for pass in [true, false] {
            for (i, m) in index.mods.iter().enumerate() {
                for (k, id) in m.ids.iter().enumerate() {
                    if (k == 0) == pass {
                        index.by_id.entry(id.clone()).or_insert(i);
                    }
                }
            }
        }
        index
    }

    fn by_id(&self, id: &str) -> Option<usize> {
        if NOT_MODS.contains(&id) {
            return None;
        }
        self.by_id.get(id).copied()
    }

    fn by_jar(&self, jar: &str) -> Option<usize> {
        self.mods.iter().position(|m| m.file_name == jar)
    }

    /// The only jar that has classes in the deepest known package of `class`.
    fn by_class(&self, class: &str) -> Option<usize> {
        if SHARED_PACKAGES.iter().any(|p| class.starts_with(p)) {
            return None;
        }
        let parts: Vec<&str> = class.split('.').collect();
        let package_len = parts.len().saturating_sub(1).min(MAX_PACKAGE_DEPTH);
        for depth in (2..=package_len).rev() {
            if let Some(jars) = self.by_package.get(&parts[..depth].join(".")) {
                return (jars.len() == 1)
                    .then(|| jars.iter().next().copied())
                    .flatten();
            }
        }
        None
    }
}

fn index_entry(index: &mut ModIndex, jar: usize, name: &str) {
    if let Some(class) = name.strip_suffix(".class") {
        if name.starts_with("META-INF/") {
            return;
        }
        let dotted = class.replace('/', ".");
        if SHARED_PACKAGES.iter().any(|p| dotted.starts_with(p)) {
            return;
        }
        let parts: Vec<&str> = dotted.split('.').collect();
        let package_len = parts.len().saturating_sub(1).min(MAX_PACKAGE_DEPTH);
        for depth in 2..=package_len {
            index
                .by_package
                .entry(parts[..depth].join("."))
                .or_default()
                .insert(jar);
        }
    } else if !name.contains('/') && name.ends_with(".json") && name.contains("mixin") {
        index.by_mixin_config.entry(name.to_string()).or_insert(jar);
    }
}

fn file_stem(file_name: &str) -> String {
    file_name
        .strip_suffix(".jar")
        .unwrap_or(file_name)
        .to_string()
}

/// What the doctor found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    /// Java ran out of the memory it was given.
    OutOfMemory,
    /// Java could not even reserve the memory it was asked for.
    HeapTooLarge,
    /// A mod or the game needs a newer Java.
    JavaTooOld { needed: Option<u32> },
    /// The crash happened in the graphics driver or OpenGL is unavailable.
    GraphicsDriver,
    /// The JVM itself crashed in native code.
    NativeCrash { library: Option<String> },
    /// Mixin could not patch the game for these mods (names).
    MixinFailed { mods: Vec<String> },
    /// The loader refused the set of mods (its explanation lines).
    IncompatibleMods { details: Vec<String> },
    /// The same mod is installed twice.
    DuplicateMods { files: Vec<String> },
    /// Code refers to a class that is not there: a missing dependency or a
    /// mod built for another version.
    MissingClass { class: String },
    /// A method or field changed between versions of the game or a library.
    VersionMismatch { member: String },
    /// A config file could not be read.
    BrokenConfig { file: String },
    /// The trace points into mods but matches no known pattern.
    ModError,
    /// Nothing recognisable.
    Unknown,
}

impl Cause {
    pub fn title(&self) -> String {
        let t = crate::core::i18n::t;
        match self {
            Self::OutOfMemory => t("Игре не хватило памяти", "The game ran out of memory").into(),
            Self::HeapTooLarge => t(
                "Java не смогла выделить столько памяти",
                "Java could not reserve that much memory",
            )
            .into(),
            Self::JavaTooOld { needed: Some(n) } => {
                crate::tr!("Нужна Java {n} или новее", "Java {n} or newer is needed")
            }
            Self::JavaTooOld { needed: None } => {
                t("Нужна более новая Java", "A newer Java is needed").into()
            }
            Self::GraphicsDriver => t(
                "Проблема с драйвером видеокарты",
                "A graphics driver problem",
            )
            .into(),
            Self::NativeCrash { library: Some(lib) } => crate::tr!(
                "Java упала в системной библиотеке {lib}",
                "Java crashed in the native library {lib}"
            ),
            Self::NativeCrash { library: None } => {
                t("Java аварийно завершилась", "Java crashed").into()
            }
            Self::MixinFailed { mods } if !mods.is_empty() => crate::tr!(
                "Мод не смог встроиться в игру: {}",
                "A mod could not hook into the game: {}",
                mods.join(", ")
            ),
            Self::MixinFailed { .. } => t(
                "Мод не смог встроиться в игру",
                "A mod could not hook into the game",
            )
            .into(),
            Self::IncompatibleMods { .. } => t(
                "Загрузчик отказался запускать этот набор модов",
                "The loader refused this set of mods",
            )
            .into(),
            Self::DuplicateMods { files } => crate::tr!(
                "Мод установлен дважды: {}",
                "A mod is installed twice: {}",
                files.join(", ")
            ),
            Self::MissingClass { class } => {
                crate::tr!("Не найден класс {class}", "Class {class} is missing")
            }
            Self::VersionMismatch { .. } => t(
                "Версии модов не подходят друг к другу",
                "Mod versions do not match each other",
            )
            .into(),
            Self::BrokenConfig { file } => crate::tr!(
                "Испорчен файл настроек {file}",
                "The config file {file} is broken"
            ),
            Self::ModError => t("Ошибка внутри мода", "An error inside a mod").into(),
            Self::Unknown => t(
                "Не удалось определить причину",
                "Could not determine the cause",
            )
            .into(),
        }
    }

    /// What to do about it.
    pub fn hint(&self) -> String {
        let t = crate::core::i18n::t;
        match self {
            Self::OutOfMemory => t(
                "Увеличьте память (RAM) в настройках лаунчера или сборки. Для больших сборок нужно 6–8 ГБ.",
                "Give the game more memory (RAM) in the launcher or instance settings. Big modpacks need 6–8 GB.",
            )
            .into(),
            Self::HeapTooLarge => t(
                "Уменьшите память (RAM) в настройках: столько свободной памяти в системе нет, или выбрана 32-битная Java.",
                "Lower the memory (RAM) in the settings: the system does not have that much free memory, or a 32-bit Java is selected.",
            )
            .into(),
            Self::JavaTooOld { needed: Some(n) } => crate::tr!(
                "Лаунчер может сам скачать Java {n} и дальше запускать эту сборку на ней.",
                "The launcher can download Java {n} and run this instance on it from now on."
            ),
            Self::JavaTooOld { needed: None } => t(
                "Если в настройках указана своя Java, выберите автоматическую. Если ошибка повторится, более новая Java нужна моду: установите её и укажите путь в настройках сборки.",
                "If a custom Java is set in the settings, switch to automatic. If the error comes back, a mod needs a newer Java: install it and set its path in the instance settings.",
            )
            .into(),
            Self::GraphicsDriver => t(
                "Обновите драйвер видеокарты с сайта NVIDIA, AMD или Intel. На ноутбуке запустите игру на дискретной видеокарте. Если недавно ставили шейдеры или моды на графику, попробуйте их выключить.",
                "Update the graphics driver from the NVIDIA, AMD or Intel website. On a laptop, run the game on the dedicated GPU. If you recently added shaders or graphics mods, try disabling them.",
            )
            .into(),
            Self::NativeCrash { .. } => t(
                "Часто это драйвер видеокарты или мод с нативным кодом. Обновите драйвер; если не поможет, выключите недавно установленные моды.",
                "Often the graphics driver or a mod with native code. Update the driver; if that does not help, disable recently installed mods.",
            )
            .into(),
            Self::MixinFailed { .. } => t(
                "Обычно мод сделан для другой версии Minecraft или конфликтует с другим модом. Обновите его или выключите.",
                "Usually the mod is made for another Minecraft version or conflicts with another mod. Update or disable it.",
            )
            .into(),
            Self::IncompatibleMods { .. } => t(
                "Подробности ниже. Установите недостающие моды или обновите те, что не подходят по версии.",
                "Details are below. Install the missing mods or update the ones with a wrong version.",
            )
            .into(),
            Self::DuplicateMods { .. } => t(
                "Оставьте один файл, остальные выключите или удалите.",
                "Keep one file and disable or delete the others.",
            )
            .into(),
            Self::MissingClass { .. } => t(
                "Скорее всего, не хватает мода-зависимости или мод сделан для другой версии игры. Проверьте обновления модов.",
                "Most likely a required mod is missing or a mod is made for another game version. Check for mod updates.",
            )
            .into(),
            Self::VersionMismatch { .. } => t(
                "Один мод ждёт другую версию игры или другого мода. Обновите моды; если не поможет, выключите подозреваемый.",
                "One mod expects another version of the game or of another mod. Update mods; if that does not help, disable the suspect.",
            )
            .into(),
            Self::BrokenConfig { .. } => t(
                "Удалите этот файл в папке config: мод создаст новый с настройками по умолчанию.",
                "Delete this file in the config folder: the mod will create a new one with default settings.",
            )
            .into(),
            Self::ModError => t(
                "Обновите подозреваемый мод или выключите его и запустите игру снова.",
                "Update the suspected mod, or disable it and start the game again.",
            )
            .into(),
            Self::Unknown => t(
                "Посмотрите вкладку «Логи» или откройте отчёт об ошибке. Если недавно меняли моды, верните сборку как было.",
                "Look at the \"Logs\" tab or open the crash report. If you changed mods recently, roll the instance back.",
            )
            .into(),
        }
    }

    /// The fix is in the launcher or instance settings (memory, Java).
    pub fn needs_settings(&self) -> bool {
        matches!(
            self,
            Self::OutOfMemory | Self::HeapTooLarge | Self::JavaTooOld { .. }
        )
    }
}

/// A mod that probably caused the crash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspect {
    pub file_name: String,
    pub name: String,
    pub score: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diagnosis {
    pub exit_code: Option<i32>,
    /// Most likely first; never empty after [`analyze`].
    pub causes: Vec<Cause>,
    /// Most likely first.
    pub suspects: Vec<Suspect>,
    /// The root exception line, for the curious.
    pub exception: Option<String>,
    pub crash_report: Option<PathBuf>,
    pub jvm_report: Option<PathBuf>,
    /// The start of the crash report (or the end of the game output), to
    /// copy and send to someone.
    pub excerpt: String,
}

/// Everything the game left behind.
#[derive(Debug, Default)]
pub struct CrashInput {
    pub exit_code: Option<i32>,
    pub log: Vec<String>,
    pub crash_report: Option<(PathBuf, String)>,
    pub jvm_report: Option<(PathBuf, String)>,
}

/// Finds a crash report and a JVM fatal error log written after
/// `launched_at` (unix seconds) in the instance folder. Blocking.
pub fn collect(
    instance_dir: &Path,
    log: Vec<String>,
    exit_code: Option<i32>,
    launched_at: u64,
) -> CrashInput {
    let since =
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(launched_at.saturating_sub(2));
    let crash_report = newest_file(&instance_dir.join("crash-reports"), since, |n| {
        n.starts_with("crash-") && n.ends_with(".txt")
    });
    let jvm_report = newest_file(instance_dir, since, |n| {
        n.starts_with("hs_err_pid") && n.ends_with(".log")
    });
    CrashInput {
        exit_code,
        log,
        crash_report: crash_report.and_then(read_report),
        jvm_report: jvm_report.and_then(read_report),
    }
}

fn newest_file(
    dir: &Path,
    since: std::time::SystemTime,
    matches: impl Fn(&str) -> bool,
) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| matches(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let modified = meta.modified().ok()?;
            (meta.is_file() && modified >= since).then(|| (modified, e.path()))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

fn read_report(path: PathBuf) -> Option<(PathBuf, String)> {
    let file = std::fs::File::open(&path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_REPORT_BYTES).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some((path, text))
}

/// Explains the crash.
pub fn analyze(input: &CrashInput, index: &ModIndex) -> Diagnosis {
    let report: Vec<&str> = input
        .crash_report
        .as_ref()
        .map(|(_, text)| text.lines().collect())
        .unwrap_or_default();
    let jvm: Vec<&str> = input
        .jvm_report
        .as_ref()
        .map(|(_, text)| text.lines().collect())
        .unwrap_or_default();
    let log: Vec<&str> = input.log.iter().map(String::as_str).collect();
    let all: Vec<&str> = report.iter().chain(&log).chain(&jvm).copied().collect();

    // The exception that ended the game: from the crash report, from the
    // copy of it the game prints, or the last stack trace in the output.
    let block = exception_block(&report)
        .or_else(|| {
            let start = log
                .iter()
                .rposition(|l| l.contains("---- Minecraft Crash Report ----"))?;
            exception_block(&log[start..])
        })
        .or_else(|| last_trace(&log))
        .unwrap_or_default();

    let mut causes = Vec::new();
    let mut scores: HashMap<usize, u32> = HashMap::new();
    let mut strong: HashSet<usize> = HashSet::new();

    let headers: Vec<&str> = block.iter().filter_map(|l| exception_header(l)).collect();
    let root = headers.last().map(|h| clip(h, 300));

    // A caught OutOfMemoryError logged as a warning (a resource pack that
    // was too big) did not end the game.
    const OOM: &str = "java.lang.OutOfMemoryError";
    let fatal_oom = block
        .iter()
        .chain(&report)
        .chain(&jvm)
        .any(|l| l.contains(OOM))
        || log.iter().any(|l| {
            l.contains(OOM)
                && (l.contains("Exception in thread")
                    || log_thread_level(l).is_some_and(|(_, level)| is_error(level)))
        });
    if fatal_oom {
        causes.push(Cause::OutOfMemory);
    }
    if all.iter().any(|l| {
        l.contains("Could not reserve enough space for")
            || l.contains("Invalid maximum heap size")
            || l.contains("Invalid initial heap size")
    }) {
        causes.push(Cause::HeapTooLarge);
    }
    if let Some(needed) = java_too_old(&all) {
        causes.push(Cause::JavaTooOld { needed });
    }
    let native = native_crash(&all);
    if graphics_problem(&all)
        || native
            .as_ref()
            .is_some_and(|lib| lib.as_deref().is_some_and(is_gpu_library))
    {
        causes.push(Cause::GraphicsDriver);
    } else if let Some(library) = native {
        causes.push(Cause::NativeCrash { library });
    } else if headers.is_empty() && is_access_violation(input.exit_code) {
        causes.push(Cause::NativeCrash { library: None });
    }

    let loud = loud_lines(&all);
    let mixin_mods = mixin_failures(&loud, index);
    if !mixin_mods.is_empty()
        || block
            .iter()
            .any(|l| l.contains("MixinTransformerError") || l.contains("MixinApplyError"))
    {
        let names = mixin_mods
            .iter()
            .map(|&i| index.mods[i].name.clone())
            .collect();
        for &i in &mixin_mods {
            *scores.entry(i).or_default() += 10;
            strong.insert(i);
        }
        causes.push(Cause::MixinFailed { mods: names });
    }

    let (mut details, mut blamed) = incompatible_mods(&all, index);
    // Forge / NeoForge: "-- Mod loading issue for: x --" sections.
    let (issues, files) = mod_loading_issues(&all);
    details.extend(issues);
    for file in files {
        if let Some(i) = index.by_jar(&file)
            && !blamed.contains(&i)
        {
            blamed.push(i);
        }
    }
    if !details.is_empty() {
        for i in blamed {
            *scores.entry(i).or_default() += 8;
            strong.insert(i);
        }
        causes.push(Cause::IncompatibleMods { details });
    }

    for files in duplicates(index) {
        causes.push(Cause::DuplicateMods { files });
    }

    for header in &headers {
        if let Some(class) =
            after_marker(header, &["NoClassDefFoundError", "ClassNotFoundException"])
        {
            let class = class
                .split_whitespace()
                .next()
                .unwrap_or("")
                .replace('/', ".");
            if !class.is_empty()
                && !causes
                    .iter()
                    .any(|c| matches!(c, Cause::MissingClass { .. }))
            {
                causes.push(Cause::MissingClass { class });
            }
        } else if let Some(member) = after_marker(
            header,
            &[
                "NoSuchMethodError",
                "NoSuchFieldError",
                "AbstractMethodError",
                "IncompatibleClassChangeError",
            ],
        ) && !causes
            .iter()
            .any(|c| matches!(c, Cause::VersionMismatch { .. }))
        {
            causes.push(Cause::VersionMismatch {
                member: clip(&member, 200),
            });
        }
    }

    // Many mods log a config they could not parse and write a fresh one; it
    // counts when it is the fatal error, or when there is no fatal trace.
    let config = broken_config(&block).or_else(|| {
        if block.is_empty() {
            broken_config(&loud)
        } else {
            None
        }
    });
    if let Some(file) = config {
        causes.push(Cause::BrokenConfig { file });
    }

    for (i, score) in frame_scores(&block, index) {
        let m = &index.mods[i];
        // A library in a trace was usually called by the real culprit.
        let score = if m.library && !strong.contains(&i) {
            score / 2
        } else {
            score
        };
        *scores.entry(i).or_default() += score;
    }

    let mut suspects: Vec<Suspect> = scores
        .into_iter()
        .filter(|(_, s)| *s >= MIN_SCORE)
        .map(|(i, score)| Suspect {
            file_name: index.mods[i].file_name.clone(),
            name: index.mods[i].name.clone(),
            score,
        })
        .collect();
    suspects.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
    suspects.truncate(MAX_SUSPECTS);

    if causes.is_empty() {
        causes.push(if suspects.is_empty() {
            Cause::Unknown
        } else {
            Cause::ModError
        });
    }

    Diagnosis {
        exit_code: input.exit_code,
        causes,
        suspects,
        exception: root,
        crash_report: input.crash_report.as_ref().map(|(p, _)| p.clone()),
        jvm_report: input.jvm_report.as_ref().map(|(p, _)| p.clone()),
        excerpt: excerpt(&report, &log),
    }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// `java.lang.Foo: message` or `Caused by: java.lang.Foo` → the header
/// without the `Caused by: ` prefix.
fn exception_header(line: &str) -> Option<&str> {
    let mut line = line.trim();
    if let Some(rest) = line.strip_prefix("Exception in thread \"")
        && let Some(end) = rest.find("\" ")
    {
        line = &rest[end + 2..];
    }
    let line = line.strip_prefix("Caused by: ").unwrap_or(line);
    let token = line.split([':', ' ']).next()?;
    let last = token.rsplit('.').next()?;
    let named = last.ends_with("Exception") || last.ends_with("Error") || last == "Throwable";
    (token.contains('.')
        && named
        && token
            .chars()
            .all(|c| c.is_alphanumeric() || "._$".contains(c)))
    .then_some(line)
}

fn is_frame(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("at ") || (t.starts_with("...") && t.ends_with("more"))
}

/// The exception after `Description:` in a crash report.
fn exception_block<'a>(report: &[&'a str]) -> Option<Vec<&'a str>> {
    let start = report.iter().position(|l| l.starts_with("Description:"))?;
    let block: Vec<&str> = report[start + 1..]
        .iter()
        .take_while(|l| !l.starts_with("A detailed walkthrough") && !l.starts_with("-- "))
        .copied()
        .filter(|l| !l.trim().is_empty())
        .collect();
    (!block.is_empty()).then_some(block)
}

/// The last stack trace in the game output: its headers and frames.
/// Traces that did not end the game are skipped: warnings and info (a failed
/// cape download, a missing optional integration) and errors on background
/// threads (Realms refusing an offline account). A fatal error on a
/// background thread reaches the main thread and the crash report anyway.
fn last_trace<'a>(log: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut limit = log.len();
    loop {
        let end = log[..limit].iter().rposition(|l| is_frame(l))?;
        let mut start = end;
        while start > 0 {
            let prev = log[start - 1];
            let t = prev.trim_start();
            if is_frame(prev)
                || t.starts_with("Caused by:")
                || t.starts_with("Suppressed:")
                || exception_header(prev).is_some()
            {
                start -= 1;
            } else {
                break;
            }
        }
        // The line before the frames, if it is not an exception line itself.
        if exception_header(log[start]).is_none() && start > 0 {
            start -= 1;
        }
        // The log message the trace belongs to: the line above it.
        let message = if exception_header(log[start]).is_some() && start > 0 {
            log[start - 1]
        } else {
            log[start]
        };
        // Java's own report of an uncaught exception ends the thread.
        let uncaught = log[start].trim_start().starts_with("Exception in thread");
        let harmless = !uncaught
            && match log_thread_level(message) {
                Some((thread, level)) => {
                    !is_error(level) || !matches!(thread, "main" | "Render thread")
                }
                // Plain stderr ("Exception in thread "main" ..."): it counts.
                None => false,
            };
        if !harmless {
            return Some(log[start..=end].to_vec());
        }
        limit = start;
    }
}

fn is_error(level: &str) -> bool {
    matches!(level, "ERROR" | "FATAL")
}

/// Lines that are not below error level. Lines without a level (an
/// exception and its frames under a log message) take the level of the
/// message above them.
fn loud_lines<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let mut quiet = false;
    lines
        .iter()
        .copied()
        .filter(|line| {
            if let Some((_, level)) = log_thread_level(line) {
                quiet = !is_error(level);
            }
            !quiet
        })
        .collect()
}

/// `[12:00:00] [Render thread/ERROR]: text` → `("Render thread", "ERROR")`.
fn log_thread_level(line: &str) -> Option<(&str, &str)> {
    const LEVELS: &[&str] = &["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"];
    for level in LEVELS {
        let marker = format!("/{level}]");
        if let Some(end) = line.find(&marker) {
            let open = line[..end].rfind('[')?;
            return Some((&line[open + 1..end], level));
        }
    }
    None
}

/// `class file version 65.0` → Java 21. `Some(None)` when a newer Java is
/// needed but the version is unknown.
fn java_too_old(lines: &[&str]) -> Option<Option<u32>> {
    let mut found = false;
    let mut needed: Option<u32> = None;
    for line in lines {
        let lower = line.to_ascii_lowercase();
        let relevant = lower.contains("unsupportedclassversionerror")
            || lower.contains("compiled by a more recent version of the java runtime");
        if !relevant {
            continue;
        }
        found = true;
        // The highest class file version in the line is the one required.
        let version = lower
            .match_indices("class file version ")
            .filter_map(|(i, m)| {
                let rest = &lower[i + m.len()..];
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                digits.parse::<u32>().ok()
            })
            .max();
        if let Some(v) = version.filter(|v| *v > 44) {
            needed = needed.max(Some(v - 44));
        }
    }
    found.then_some(needed)
}

fn graphics_problem(lines: &[&str]) -> bool {
    const SIGNS: &[&str] = &[
        "glfw error 65542",
        "glfw error 65543",
        "the driver does not appear to support opengl",
        "pixel format not accelerated",
        "couldn't set pixel format",
        "no opengl context",
        "failed to create the opengl context",
        "unable to create opengl context",
    ];
    lines.iter().any(|l| {
        let lower = l.to_ascii_lowercase();
        SIGNS.iter().any(|s| lower.contains(s))
    })
}

fn is_gpu_library(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    GPU_LIBRARIES.iter().any(|g| lower.contains(g))
}

/// A JVM fatal error: `Some(library of the problematic frame)`.
fn native_crash(lines: &[&str]) -> Option<Option<String>> {
    let crashed = lines.iter().any(|l| {
        l.contains("A fatal error has been detected by the Java Runtime Environment")
            || l.contains("EXCEPTION_ACCESS_VIOLATION")
            || l.contains("SIGSEGV")
    });
    if !crashed {
        return None;
    }
    // # Problematic frame:
    // # C  [atio6axx.dll+0x1234]
    let library = lines
        .iter()
        .position(|l| l.contains("Problematic frame:"))
        .and_then(|i| lines.get(i + 1))
        .and_then(|l| {
            // `# C  [lib.dll+0x..]` is native code; `# J ...` / `# j ...`
            // is Java code, whose brackets hold an address, not a library.
            let kind = l.trim_start_matches('#').trim_start();
            if !(kind.starts_with("C ") || kind.starts_with("V ")) {
                return None;
            }
            let start = l.find('[')? + 1;
            let rest = &l[start..];
            let end = rest.find(['+', ']'])?;
            let lib = rest[..end].trim();
            (!lib.is_empty()).then(|| lib.to_string())
        });
    Some(library)
}

/// Windows access violation / stack buffer overrun exit codes.
fn is_access_violation(code: Option<i32>) -> bool {
    matches!(code, Some(-1073741819) | Some(-1073740791))
}

/// Mods named in Mixin errors (not warnings).
fn mixin_failures(lines: &[&str], index: &ModIndex) -> Vec<usize> {
    let mut found = Vec::new();
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("mixin") {
            continue;
        }
        let failed = [
            "mixin apply",
            "failed",
            "critical injection",
            "invalidinjectionexception",
            "invalidmixinexception",
            "mixintransformererror",
            "mixinapplyerror",
        ]
        .iter()
        .any(|s| lower.contains(s));
        if !failed {
            continue;
        }
        let mut hits = Vec::new();
        for marker in ["for mod ", "from mod "] {
            for (i, m) in line.match_indices(marker) {
                let id: String = line[i + m.len()..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || "_-".contains(*c))
                    .collect();
                hits.extend(index.by_id(&id));
            }
        }
        for config in mixin_configs(line) {
            hits.extend(index.by_mixin_config.get(config).copied());
        }
        for i in hits {
            if !found.contains(&i) {
                found.push(i);
            }
        }
    }
    found
}

/// `sodium.mixins.json` tokens in a line.
fn mixin_configs(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (end, _) in line.match_indices(".json") {
        let end = end + ".json".len();
        // Byte index after the last character that cannot be in a file name
        // (it may be several bytes long: “, », NBSP).
        let start = line[..end]
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_alphanumeric() || "._-".contains(*c)))
            .map_or(0, |(i, c)| i + c.len_utf8());
        let token = &line[start..end];
        if token.contains("mixin") {
            out.push(token);
        }
    }
    out
}

/// Lines of the loader's "incompatible mod set" explanation and the mods
/// they blame (the first mod named on each line).
fn incompatible_mods(lines: &[&str], index: &ModIndex) -> (Vec<String>, Vec<usize>) {
    let Some(start) = lines.iter().position(|l| {
        let lower = l.to_ascii_lowercase();
        lower.contains("incompatible mod set") || lower.contains("incompatible mods found")
    }) else {
        return (Vec::new(), Vec::new());
    };
    let mut details = Vec::new();
    let mut blamed = Vec::new();
    for line in lines.iter().skip(start + 1).take(40) {
        let Some(item) = line.trim().strip_prefix("- ") else {
            continue;
        };
        let item = item.trim();
        if details.iter().any(|d: &String| d == item) {
            continue;
        }
        // "Mod 'Iris' (iris) 1.6.4 requires ... of mod 'Sodium' (sodium)".
        if let Some(i) = first_mod_id(item).and_then(|id| index.by_id(&id))
            && !blamed.contains(&i)
        {
            blamed.push(i);
        }
        details.push(clip(item, 300));
        if details.len() >= 8 {
            break;
        }
    }
    (details, blamed)
}

/// Error and fatal lines of the game output with the exception lines and
/// stack frames under them (up to `MAX_FRAMES` per error), to copy.
pub fn error_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    const MAX_FRAMES: usize = 25;
    // Consequences repeated for every event once loading broke (NeoForge).
    const NOISE: &[&str] = &["Cowardly refusing to send event"];
    let mut out = Vec::new();
    let mut in_error = false;
    let mut frames = 0;
    for line in lines {
        let continuation = log_thread_level(line).is_none();
        if let Some((_, level)) = log_thread_level(line) {
            in_error = is_error(level) && !NOISE.iter().any(|n| line.contains(n));
            frames = 0;
        } else if exception_header(line).is_some() && !in_error {
            // Plain stderr ("Exception in thread ...").
            in_error = line.trim_start().starts_with("Exception in thread");
            frames = 0;
        }
        if !in_error {
            continue;
        }
        if continuation {
            frames += 1;
            if frames > MAX_FRAMES {
                continue;
            }
        }
        out.push(line);
    }
    out
}

/// Failure messages and mod files from Forge / NeoForge crash reports:
///
/// ```text
/// -- Mod loading issue for: rgp_client --
/// Details:
///     Mod file: /C:/.../mods/rgp-client-3.0.0.jar
///     Failure message: Mod rgp_client requires ftblibrary 2101.1.3 or above
///         Currently, ftblibrary is not installed
///     Mod version: 3.0.0
/// ```
fn mod_loading_issues(lines: &[&str]) -> (Vec<String>, Vec<String>) {
    const FIELDS_AFTER: &[&str] = &["Mod version:", "Mod issues URL:", "Exception message:"];
    let mut details = Vec::new();
    let mut files = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i]
            .trim_start()
            .starts_with("-- Mod loading issue for:")
        {
            i += 1;
            continue;
        }
        i += 1;
        while i < lines.len() && !lines[i].trim_start().starts_with("-- ") {
            let line = lines[i].trim();
            if let Some(path) = line.strip_prefix("Mod file:") {
                let name = path.trim().rsplit(['/', '\\']).next().unwrap_or("");
                let name = name.replace("%20", " ");
                if !name.is_empty() && !files.contains(&name) {
                    files.push(name);
                }
            } else if let Some(message) = line.strip_prefix("Failure message:") {
                let mut text = message.trim().to_string();
                // The message goes on in more indented lines.
                while let Some(next) = lines.get(i + 1).map(|l| l.trim()) {
                    if next.is_empty()
                        || next.starts_with("-- ")
                        || FIELDS_AFTER.iter().any(|f| next.starts_with(f))
                    {
                        break;
                    }
                    if !text.ends_with(['.', '!', ':']) {
                        text.push('.');
                    }
                    text.push(' ');
                    text.push_str(next);
                    i += 1;
                }
                let text = clip(&text, 300);
                if !text.is_empty() && !details.contains(&text) {
                    details.push(text);
                }
            }
            i += 1;
        }
    }
    (details, files)
}

/// The useful start of the crash report (without the long system details),
/// or the last lines of the game output.
fn excerpt(report: &[&str], log: &[&str]) -> String {
    const MAX_LINES: usize = 80;
    let lines: Vec<&str> = if report.is_empty() {
        log[log.len().saturating_sub(MAX_LINES)..].to_vec()
    } else {
        report
            .iter()
            .take_while(|l| !l.starts_with("-- System Details --"))
            .take(MAX_LINES)
            .copied()
            .collect()
    };
    clip(lines.join("\n").trim(), 8000)
}

fn first_mod_id(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("mod '")?;
    let rest = &text[at..];
    let open = rest.find("' (")? + 3;
    let close = rest[open..].find(')')?;
    Some(rest[open..open + close].to_string())
}

/// Groups of jars that declare the same mod id.
fn duplicates(index: &ModIndex) -> Vec<Vec<String>> {
    let mut by_id: HashMap<&str, Vec<String>> = HashMap::new();
    for m in &index.mods {
        if let Some(id) = m.ids.first() {
            by_id.entry(id).or_default().push(m.file_name.clone());
        }
    }
    let mut groups: Vec<Vec<String>> = by_id.into_values().filter(|f| f.len() > 1).collect();
    groups.sort();
    groups
}

/// Text after `marker: ` in an exception header.
fn after_marker(header: &str, markers: &[&str]) -> Option<String> {
    let token = header.split([':', ' ']).next()?;
    if !markers.iter().any(|m| token.ends_with(m)) {
        return None;
    }
    Some(
        header[token.len()..]
            .trim_start_matches(':')
            .trim()
            .to_string(),
    )
}

/// A config file named in a parse error.
fn broken_config(lines: &[&str]) -> Option<String> {
    const SIGNS: &[&str] = &[
        "jsonsyntaxexception",
        "malformedjsonexception",
        "failed to load config",
        "failed to read config",
        "error loading config",
        "parsingexception",
        "tomlparseexception",
    ];
    const EXTENSIONS: &[&str] = &[
        ".json",
        ".json5",
        ".toml",
        ".properties",
        ".yml",
        ".yaml",
        ".cfg",
    ];
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if !SIGNS.iter().any(|s| lower.contains(s)) {
            continue;
        }
        for (i, _) in lower.match_indices("config") {
            let after = &line[i..];
            if !after[6..].starts_with(['/', '\\']) {
                continue;
            }
            let end = after
                .find(|c: char| c.is_whitespace() || "'\"`,;()[]".contains(c))
                .unwrap_or(after.len());
            let path = after[..end].trim_end_matches(['.', ':']);
            let lower_path = path.to_ascii_lowercase();
            if EXTENSIONS.iter().any(|e| lower_path.ends_with(e)) {
                return Some(path.replace('\\', "/"));
            }
        }
    }
    None
}

/// Scores of mods seen in the trace. Frames near the top of the root cause
/// weigh most.
fn frame_scores(block: &[&str], index: &ModIndex) -> HashMap<usize, u32> {
    // Split into sections at each "Caused by:".
    let mut sections: Vec<Vec<&str>> = vec![Vec::new()];
    for line in block {
        if line.trim_start().starts_with("Caused by:")
            && let Some(last) = sections.last()
            && !last.is_empty()
        {
            sections.push(Vec::new());
        }
        if is_frame(line)
            && let Some(last) = sections.last_mut()
        {
            last.push(line);
        }
    }
    let root = sections.len() - 1;
    let mut scores: HashMap<usize, u32> = HashMap::new();
    for (s, frames) in sections.iter().enumerate() {
        let mut section: HashMap<usize, u32> = HashMap::new();
        for (pos, frame) in frames.iter().enumerate() {
            let Some((i, mixin)) = frame_mod(frame, index) else {
                continue;
            };
            let mut weight = match pos {
                0..=2 => 6,
                3..=9 => 3,
                _ => 1,
            };
            if s != root {
                weight = (weight / 2).max(1);
            }
            if mixin {
                weight += 2;
            }
            *section.entry(i).or_default() += weight;
        }
        for (i, score) in section {
            *scores.entry(i).or_default() += score.min(14);
        }
    }
    scores
}

/// The mod a stack frame belongs to; `true` when it is a Mixin handler that
/// mod injected into someone else's code.
fn frame_mod(frame: &str, index: &ModIndex) -> Option<(usize, bool)> {
    let rest = frame.trim_start().strip_prefix("at ")?;
    let paren = rest.find('(').unwrap_or(rest.len());
    let mut qualified = &rest[..paren];
    // Module prefixes: `TRANSFORMER/sodium@0.5.3/me.jelly...`.
    if let Some(slash) = qualified.rfind('/') {
        let module = &qualified[..slash];
        qualified = &qualified[slash + 1..];
        let module_id = module.rsplit('/').next().unwrap_or(module);
        let id = module_id.split('@').next().unwrap_or(module_id);
        if let Some(i) = index.by_id(id) {
            return Some((i, false));
        }
    }
    let (class, method) = qualified.rsplit_once('.').unwrap_or((qualified, ""));
    // `handler$zza000$sodium$onRender`: the mod id sits between `$`.
    let parts: Vec<&str> = method.split('$').collect();
    if parts.len() >= 3 && parts[0] != "lambda" {
        for part in &parts[1..] {
            if part.len() >= 3
                && let Some(i) = index.by_id(part)
            {
                return Some((i, true));
            }
        }
    }
    // `~[sodium-fabric-0.5.3.jar:?]` after the source location.
    let tail = &rest[paren..];
    if let Some(open) = tail.rfind('[') {
        let inside = &tail[open + 1..];
        let end = inside.find([':', ']']).unwrap_or(inside.len());
        let jar = &inside[..end];
        if jar.ends_with(".jar")
            && let Some(i) = index.by_jar(jar)
        {
            return Some((i, false));
        }
    }
    index.by_class(class).map(|i| (i, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::mods::deps::Dep;

    fn meta(id: &str, name: &str, depends: &[&str]) -> ModMeta {
        ModMeta {
            file_name: String::new(),
            id: id.into(),
            name: name.into(),
            version: "1".into(),
            provides: vec![(id.into(), "1".into())],
            depends: depends
                .iter()
                .map(|d| Dep {
                    id: d.to_string(),
                    ranges: vec!["*".into()],
                })
                .collect(),
            breaks: Vec::new(),
        }
    }

    fn index() -> ModIndex {
        ModIndex::from_jars(vec![
            (
                "sodium-fabric-0.5.3.jar".into(),
                Some(meta("sodium", "Sodium", &[])),
                vec![
                    "me/jellysquid/mods/sodium/client/SodiumClientMod.class".into(),
                    "me/jellysquid/mods/sodium/client/render/Renderer.class".into(),
                    "sodium.mixins.json".into(),
                ],
            ),
            (
                "lithium-fabric-0.11.jar".into(),
                Some(meta("lithium", "Lithium", &[])),
                vec!["me/jellysquid/mods/lithium/common/Lithium.class".into()],
            ),
            (
                "iris-1.6.jar".into(),
                Some(meta("iris", "Iris", &["sodium"])),
                vec![
                    "net/coderbot/iris/Iris.class".into(),
                    "mixins.iris.json".into(),
                    // A shaded library must not make Iris the owner of Gson.
                    "com/google/gson/Gson.class".into(),
                ],
            ),
            (
                "plain.jar".into(),
                None,
                vec!["org/example/plain/Main.class".into()],
            ),
        ])
    }

    fn input(log: &str) -> CrashInput {
        CrashInput {
            exit_code: Some(1),
            log: log.lines().map(str::to_string).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn index_tells_mods_apart_by_package() {
        let idx = index();
        assert_eq!(
            idx.by_class("me.jellysquid.mods.sodium.client.render.Renderer"),
            Some(0)
        );
        assert_eq!(
            idx.by_class("me.jellysquid.mods.lithium.common.Lithium"),
            Some(1)
        );
        // Shared parent package: ambiguous.
        assert_eq!(idx.by_class("me.jellysquid.mods.Other"), None);
        assert_eq!(idx.by_class("com.google.gson.Gson"), None);
        assert_eq!(idx.by_class("net.minecraft.class_310"), None);
        assert_eq!(idx.by_class("org.example.plain.Main"), Some(3));
        assert!(idx.mods[0].library, "iris depends on sodium");
        assert_eq!(idx.mods[3].name, "plain");
        assert_eq!(idx.by_mixin_config.get("mixins.iris.json"), Some(&2));
    }

    #[test]
    fn out_of_memory() {
        let d = analyze(
            &input(
                "[Render thread/ERROR]: oops\njava.lang.OutOfMemoryError: Java heap space\n\tat java.util.Arrays.copyOf(Arrays.java:1)",
            ),
            &index(),
        );
        assert_eq!(d.causes, vec![Cause::OutOfMemory]);
        assert!(d.causes[0].needs_settings());
    }

    #[test]
    fn java_version_from_class_file_version() {
        let log = "Exception in thread \"main\" java.lang.UnsupportedClassVersionError: net/minecraft/client/main/Main has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0";
        let d = analyze(&input(log), &index());
        assert_eq!(d.causes[0], Cause::JavaTooOld { needed: Some(21) });
    }

    #[test]
    fn graphics_driver_from_jvm_report() {
        let mut inp = input("");
        inp.jvm_report = Some((
            PathBuf::from("hs_err_pid1.log"),
            "#\n# A fatal error has been detected by the Java Runtime Environment:\n#\n#  EXCEPTION_ACCESS_VIOLATION (0xc0000005)\n# Problematic frame:\n# C  [atio6axx.dll+0x1c4f2a]\n".into(),
        ));
        let d = analyze(&inp, &index());
        assert_eq!(d.causes, vec![Cause::GraphicsDriver]);
        assert_eq!(d.jvm_report, Some(PathBuf::from("hs_err_pid1.log")));

        let mut inp = input("");
        inp.jvm_report = Some((
            PathBuf::from("hs_err_pid2.log"),
            "# EXCEPTION_ACCESS_VIOLATION\n# Problematic frame:\n# C  [lwjgl.dll+0x1234]\n".into(),
        ));
        let d = analyze(&inp, &index());
        assert_eq!(
            d.causes,
            vec![Cause::NativeCrash {
                library: Some("lwjgl.dll".into())
            }]
        );
        let d = analyze(
            &input("GLFW error 65542: WGL: The driver does not appear to support OpenGL"),
            &index(),
        );
        assert_eq!(d.causes, vec![Cause::GraphicsDriver]);
    }

    #[test]
    fn mixin_failure_names_the_mod() {
        let log = "[main/ERROR]: Mixin apply for mod sodium failed sodium.mixins.json:MixinWorldRenderer from mod sodium -> net.minecraft.class_761: org.spongepowered.asm.mixin.injection.throwables.InvalidInjectionException Critical injection failure
[main/WARN]: @Mixin target x was not found mixins.iris.json:Foo from mod iris";
        let d = analyze(&input(log), &index());
        assert_eq!(
            d.causes,
            vec![Cause::MixinFailed {
                mods: vec!["Sodium".into()]
            }]
        );
        assert_eq!(d.suspects[0].name, "Sodium");
        assert_eq!(
            d.suspects.len(),
            1,
            "warnings do not count: {:?}",
            d.suspects
        );
    }

    #[test]
    fn mixin_config_without_mod_id() {
        let log = "[main/FATAL]: Mixin [mixins.iris.json:MixinGameRenderer] from phase [DEFAULT] in config [mixins.iris.json] FAILED during APPLY";
        let d = analyze(&input(log), &index());
        assert_eq!(d.suspects[0].name, "Iris");
    }

    #[test]
    fn fabric_incompatible_mod_set() {
        let log = "[main/ERROR]: Incompatible mods found!
net.fabricmc.loader.impl.FormattedException: Mod resolution encountered an incompatible mod set!
A potential solution has been determined:
\t - Install fabric-api, any version.
Unmet dependency listing:
\t - Mod 'Iris' (iris) 1.6 requires any version of fabric-api, which is missing!
\t - Mod 'Iris' (iris) 1.6 requires any version of fabric-api, which is missing!
\tat net.fabricmc.loader.impl.FormattedException.ofLocalized(FormattedException.java:51)";
        let d = analyze(&input(log), &index());
        let Cause::IncompatibleMods { details } = &d.causes[0] else {
            panic!("{:?}", d.causes);
        };
        assert_eq!(details.len(), 2, "duplicates removed: {details:?}");
        assert_eq!(d.suspects[0].name, "Iris");
    }

    #[test]
    fn crash_report_trace_blames_the_mod_at_the_top() {
        let mut inp = input("");
        inp.crash_report = Some((
            PathBuf::from("crash.txt"),
            "---- Minecraft Crash Report ----
// Who set us up the TNT?

Time: 2026-12-16
Description: Rendering overlay

java.lang.NullPointerException: Cannot invoke \"Object.hashCode()\" because \"key\" is null
\tat net.coderbot.iris.Iris.getPipeline(Iris.java:120) ~[iris-1.6.jar:?]
\tat net.minecraft.class_757.handler$zza000$iris$onRender(class_757.java:9) ~[client-intermediary.jar:?]
\tat me.jellysquid.mods.sodium.client.render.Renderer.draw(Renderer.java:5) ~[sodium-fabric-0.5.3.jar:?]
\tat net.minecraft.class_310.method_1514(class_310.java:1) ~[client-intermediary.jar:?]


A detailed walkthrough of the error, its code path and all known details is as follows:
---------------------------------------------------------------------------------------
-- Head --
\tat me.jellysquid.mods.lithium.common.Lithium.x(Lithium.java:1)
"
            .into(),
        ));
        let d = analyze(&inp, &index());
        assert_eq!(d.causes, vec![Cause::ModError]);
        let names: Vec<&str> = d.suspects.iter().map(|s| s.name.as_str()).collect();
        // Sodium only called into Iris and is Iris's dependency: not blamed.
        assert_eq!(names, ["Iris"], "{:?}", d.suspects);
        assert!(
            d.exception
                .unwrap()
                .starts_with("java.lang.NullPointerException")
        );
    }

    #[test]
    fn last_trace_in_log_with_caused_by() {
        let log = "[Render thread/INFO]: fine
[Render thread/ERROR]: Unreported exception thrown!
java.lang.RuntimeException: wrapped
\tat net.minecraft.class_310.method_1514(class_310.java:1)
Caused by: java.lang.NoSuchMethodError: 'void net.minecraft.class_1.method_2()'
\tat org.example.plain.Main.run(Main.java:3)
\tat org.example.plain.Main.main(Main.java:1)
\t... 5 more";
        let d = analyze(&input(log), &index());
        assert_eq!(
            d.causes,
            vec![Cause::VersionMismatch {
                member: "'void net.minecraft.class_1.method_2()'".into()
            }]
        );
        assert_eq!(d.suspects[0].file_name, "plain.jar");
        assert!(
            d.exception
                .unwrap()
                .starts_with("java.lang.NoSuchMethodError")
        );
    }

    #[test]
    fn errors_on_background_threads_are_not_crashes() {
        // Taken from a real log: Realms refuses offline accounts.
        let log = "[05:34:08] [Download-2/ERROR]: Failed to fetch Realms feature flags
com.mojang.realmsclient.exception.RealmsServiceException: Realms authentication error
	at knot//com.mojang.realmsclient.client.RealmsClient.execute(RealmsClient.java:703)
	at knot//org.example.plain.Main.run(Main.java:1)";
        let d = analyze(&input(log), &index());
        assert_eq!(d.causes, vec![Cause::Unknown]);
        assert!(d.exception.is_none());
        assert_eq!(
            log_thread_level("[05:34:08] [Render thread/FATAL]: x"),
            Some(("Render thread", "FATAL"))
        );
        // The `knot//` class loader prefix is not a module name.
        let log = "[Render thread/ERROR]: boom
java.lang.IllegalStateException: x
	at knot//org.example.plain.Main.run(Main.java:1)";
        assert_eq!(
            analyze(&input(log), &index()).suspects[0].file_name,
            "plain.jar"
        );
    }

    #[test]
    fn non_ascii_around_mixin_configs_does_not_panic() {
        for line in [
            "[main/ERROR]: Mixin failed “sodium.mixins.json”",
            "[main/ERROR]: Mixin apply failed «sodium.mixins.json» → x",
            "[main/ERROR]: Mixin failed\u{a0}sodium.mixins.json",
            "[main/ERROR]: Mixin failed ✓.json",
        ] {
            let d = analyze(&input(line), &index());
            assert!(!d.causes.is_empty(), "{line}");
        }
        let d = analyze(
            &input("[main/ERROR]: Mixin failed «sodium.mixins.json»"),
            &index(),
        );
        assert_eq!(d.suspects[0].name, "Sodium");
    }

    #[test]
    fn error_lines_keep_errors_and_their_traces() {
        let log = [
            "[main/INFO]: fine",
            "[main/WARN]: Failed to process texture",
            "java.net.http.HttpTimeoutException: timed out",
            "[Render thread/FATAL]: Error during pre-loading phase: Mod a requires b",
            "Currently, b is not installed",
            "[Render thread/ERROR]: Cowardly refusing to send event x to a broken mod state",
            "[Render thread/INFO]: Stopping!",
            "Exception in thread \"main\" java.lang.Error: x",
            "\tat a.B.c(B.java:1)",
        ];
        assert_eq!(
            error_lines(log),
            vec![
                "[Render thread/FATAL]: Error during pre-loading phase: Mod a requires b",
                "Currently, b is not installed",
                "Exception in thread \"main\" java.lang.Error: x",
                "\tat a.B.c(B.java:1)",
            ]
        );
    }

    #[test]
    fn neoforge_mod_loading_issue() {
        // Taken from a real NeoForge 1.21.1 crash report.
        let mut inp = input("");
        inp.exit_code = Some(0);
        inp.crash_report = Some((
            PathBuf::from("crash-fml.txt"),
            "---- Minecraft Crash Report ----
// You're mean.

Time: 2026-12-16 20:45:14
Description: Mod loading failures have occurred; consult the issue messages for more details

net.neoforged.neoforge.logging.CrashReportExtender$ModLoadingCrashException: Mod loading has failed


A detailed walkthrough of the error, its code path and all known details is as follows:
---------------------------------------------------------------------------------------

-- Mod loading issue for: rgp_client --
Details:
\tMod file: /C:/Users/User/AppData/Roaming/B1 Launcher/instances/stoneblock/mods/plain.jar
\tFailure message: Mod rgp_client requires ftblibrary 2101.1.3 or above
\t\tCurrently, ftblibrary is not installed
\t\t
\tMod version: 3.0.0+mc21.1-neoforge
\tMod issues URL: <No issues URL found>
\tException message: <No associated exception found>

-- System Details --
Details:
\tMinecraft Version: 1.21.1"
                .into(),
        ));
        let d = analyze(&inp, &index());
        assert_eq!(
            d.causes,
            vec![Cause::IncompatibleMods {
                details: vec![
                    "Mod rgp_client requires ftblibrary 2101.1.3 or above. Currently, ftblibrary is not installed".into()
                ]
            }]
        );
        assert_eq!(d.suspects[0].file_name, "plain.jar");
        assert!(d.excerpt.contains("Mod loading issue for: rgp_client"));
        assert!(!d.excerpt.contains("System Details"));
    }

    #[test]
    fn exception_under_a_warning_is_quiet() {
        // An optional mixin failed and was skipped; the game then ran out
        // of memory. Found by the tester agent.
        let log = "[12:00:00] [main/WARN]: Mixin apply failed, skipping optional mixin
org.spongepowered.asm.mixin.injection.throwables.InvalidInjectionException: Critical injection failure [sodium.mixins.json:MixinFoo from mod sodium]
\tat org.spongepowered.asm.mixin.injection.struct.InjectionInfo.validateTargets(InjectionInfo.java:1)
[12:01:00] [Render thread/ERROR]: Reported exception thrown!
java.lang.OutOfMemoryError: Java heap space
\tat net.minecraft.class_1.a(class_1.java:1)";
        let d = analyze(&input(log), &index());
        assert_eq!(d.causes, vec![Cause::OutOfMemory]);
        assert!(d.suspects.is_empty(), "{:?}", d.suspects);
    }

    #[test]
    fn uncaught_exception_after_an_info_line_counts() {
        let log = "[main/INFO]: Loading Minecraft
Exception in thread \"main\" java.lang.NoClassDefFoundError: net/coderbot/iris/Missing
\tat net.coderbot.iris.Iris.init(Iris.java:1)";
        let d = analyze(&input(log), &index());
        assert_eq!(
            d.causes,
            vec![Cause::MissingClass {
                class: "net.coderbot.iris.Missing".into()
            }]
        );
        assert_eq!(d.suspects[0].name, "Iris");
    }

    #[test]
    fn java_frame_in_jvm_report_is_not_a_library() {
        let mut inp = input("");
        inp.jvm_report = Some((
            PathBuf::from("hs_err_pid3.log"),
            "# EXCEPTION_ACCESS_VIOLATION\n# Problematic frame:\n# J 12345 c2 java.util.HashMap.get(Ljava/lang/Object;)Ljava/lang/Object; java.base (23 bytes) @ 0x1 [0x00007ff6a1b2c380+0x54]\n".into(),
        ));
        assert_eq!(
            analyze(&inp, &index()).causes,
            vec![Cause::NativeCrash { library: None }]
        );
    }

    #[test]
    fn recovered_problems_are_not_the_cause() {
        // A caught OutOfMemoryError logged as a warning, then a real crash.
        let log = "[Worker-1/WARN]: Could not load a huge texture
java.lang.OutOfMemoryError: Java heap space
[Render thread/ERROR]: Failed to load config file config/iris.json: com.google.gson.JsonSyntaxException: x
[Render thread/ERROR]: Unreported exception thrown!
java.lang.IllegalStateException: boom
\tat org.example.plain.Main.run(Main.java:3)";
        let d = analyze(&input(log), &index());
        assert_eq!(d.causes, vec![Cause::ModError], "{:?}", d.causes);
        // Without a fatal trace the config error is the best lead.
        let log = "[Render thread/ERROR]: Failed to load config file config/iris.json: com.google.gson.JsonSyntaxException: x";
        assert_eq!(
            analyze(&input(log), &index()).causes,
            vec![Cause::BrokenConfig {
                file: "config/iris.json".into()
            }]
        );
        // Java's own report of an uncaught OutOfMemoryError counts.
        let log =
            "Exception in thread \"Render thread\" java.lang.OutOfMemoryError: Java heap space";
        assert_eq!(
            analyze(&input(log), &index()).causes,
            vec![Cause::OutOfMemory]
        );
    }

    #[test]
    fn warnings_with_traces_are_not_crashes() {
        // Taken from a real log: a cape download timed out, the game went on.
        let log =
            "[05:34:40] [Cape-0/WARN]: Failed to process texture[url='https://example.org/cape']
java.net.http.HttpTimeoutException: request timed out
	at org.example.plain.Main.fetch(Main.java:1)
[05:35:25] [Render thread/INFO]: Stopping!";
        let d = analyze(&input(log), &index());
        assert_eq!(d.causes, vec![Cause::Unknown]);
        assert!(d.suspects.is_empty() && d.exception.is_none());

        // An earlier real error is still found behind a later warning.
        let log = "[main/ERROR]: Unreported exception thrown!
java.lang.IllegalStateException: boom
	at org.example.plain.Main.run(Main.java:3)
[Cape-0/WARN]: Failed to process texture
java.net.http.HttpTimeoutException: request timed out
	at net.coderbot.iris.Iris.fetch(Iris.java:1)";
        let d = analyze(&input(log), &index());
        assert_eq!(d.suspects[0].file_name, "plain.jar", "{:?}", d.suspects);
    }

    #[test]
    fn missing_class_and_broken_config() {
        let log = "java.lang.NoClassDefFoundError: me/shedaniel/clothconfig2/api/ConfigBuilder
\tat net.coderbot.iris.Iris.init(Iris.java:1)";
        let d = analyze(&input(log), &index());
        assert_eq!(
            d.causes,
            vec![Cause::MissingClass {
                class: "me.shedaniel.clothconfig2.api.ConfigBuilder".into()
            }]
        );
        let log = "[main/ERROR]: Failed to load config file config\\sodium-options.json: com.google.gson.JsonSyntaxException: Expected BEGIN_OBJECT";
        let d = analyze(&input(log), &index());
        assert_eq!(
            d.causes,
            vec![Cause::BrokenConfig {
                file: "config/sodium-options.json".into()
            }]
        );
    }

    #[test]
    fn duplicates_and_unknown() {
        let idx = ModIndex::from_jars(vec![
            ("a-1.jar".into(), Some(meta("a", "A", &[])), Vec::new()),
            ("a-2.jar".into(), Some(meta("a", "A", &[])), Vec::new()),
        ]);
        let d = analyze(&input("Game exited"), &idx);
        assert_eq!(
            d.causes,
            vec![Cause::DuplicateMods {
                files: vec!["a-1.jar".into(), "a-2.jar".into()]
            }]
        );
        let d = analyze(&input("nothing useful"), &index());
        assert_eq!(d.causes, vec![Cause::Unknown]);
        assert!(d.suspects.is_empty());
        let mut inp = input("");
        inp.exit_code = Some(-1073741819);
        assert_eq!(
            analyze(&inp, &index()).causes,
            vec![Cause::NativeCrash { library: None }]
        );
    }

    #[test]
    fn library_scores_are_halved() {
        // Sodium is a dependency of Iris: when both appear equally, Iris wins.
        let log = "java.lang.IllegalStateException: boom
\tat me.jellysquid.mods.sodium.client.render.Renderer.a(Renderer.java:1)
\tat net.coderbot.iris.Iris.b(Iris.java:1)";
        let d = analyze(&input(log), &index());
        assert_eq!(d.suspects[0].name, "Iris", "{:?}", d.suspects);
    }

    #[test]
    fn finds_reports_written_after_launch() {
        let dir = std::env::temp_dir().join(format!(
            "b1-crash-{}",
            crate::core::snapshot::unique_suffix()
        ));
        std::fs::create_dir_all(dir.join("crash-reports")).unwrap();
        std::fs::write(
            dir.join("crash-reports/crash-2026-12-16_10.00.00-client.txt"),
            "Description: x",
        )
        .unwrap();
        std::fs::write(dir.join("hs_err_pid42.log"), "# SIGSEGV").unwrap();
        std::fs::write(dir.join("crash-reports/notes.txt"), "ignored").unwrap();
        let now = crate::core::instance::now_unix();
        let inp = collect(&dir, Vec::new(), Some(1), now);
        assert!(inp.crash_report.is_some());
        assert!(inp.jvm_report.is_some());
        // Files from before the launch are old crashes.
        let inp = collect(&dir, Vec::new(), Some(1), now + 3600);
        assert!(inp.crash_report.is_none() && inp.jvm_report.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Indexes a real mods folder and checks that each jar is recognised by
    /// one of its own classes:
    /// `B1_MODS_DIR=<dir> cargo test real_mod_index -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_mod_index() {
        let dir = PathBuf::from(std::env::var("B1_MODS_DIR").expect("B1_MODS_DIR"));
        let started = std::time::Instant::now();
        let idx = ModIndex::build(&dir);
        println!("{} jars indexed in {:?}", idx.mods.len(), started.elapsed());
        let mut recognised = 0;
        for (i, m) in idx.mods.iter().enumerate() {
            let file = std::fs::File::open(dir.join(&m.file_name)).unwrap();
            let zip = zip::ZipArchive::new(file).unwrap();
            let class = zip
                .file_names()
                .filter_map(Result::ok)
                .filter(|n| n.ends_with(".class") && !n.starts_with("META-INF/"))
                .map(|n| n.trim_end_matches(".class").replace('/', "."))
                .find(|c| idx.by_class(c).is_some());
            let owner = class.as_deref().and_then(|c| idx.by_class(c));
            if owner == Some(i) {
                recognised += 1;
            }
            println!(
                "{:45} lib={:5} ids={:?} -> {:?}",
                m.file_name,
                m.library,
                m.ids.iter().take(2).collect::<Vec<_>>(),
                class
            );
        }
        println!("recognised by own class: {recognised}/{}", idx.mods.len());
        if let Ok(log) = std::env::var("B1_LOG") {
            let text = String::from_utf8_lossy(&std::fs::read(log).unwrap()).into_owned();
            let crash_report = std::env::var("B1_REPORT").ok().map(|p| {
                let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
                (PathBuf::from(p), text)
            });
            let input = CrashInput {
                exit_code: Some(1),
                log: text.lines().map(str::to_string).collect(),
                crash_report,
                ..Default::default()
            };
            println!("{:#?}", analyze(&input, &idx));
            let errors = error_lines(input.log.iter().map(String::as_str));
            println!("--- error lines: {} of {}", errors.len(), input.log.len());
            for line in errors.iter().take(40) {
                println!("{line}");
            }
        }
    }

    #[test]
    fn exception_headers() {
        assert!(exception_header("java.lang.RuntimeException: x").is_some());
        assert!(exception_header("Caused by: java.lang.Error").is_some());
        assert!(exception_header("[Render thread/ERROR]: Reported exception").is_none());
        assert!(exception_header("Exception in thread main").is_none());
        assert_eq!(
            exception_header("Exception in thread \"main\" java.lang.Error: x"),
            Some("java.lang.Error: x")
        );
    }
}
