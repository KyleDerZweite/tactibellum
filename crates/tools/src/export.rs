//! Read configuration MonoBehaviours through a bounded, local AssetRipper process.

use crate::Result;
use digest_io::HashReader;
use scraper::{Html, Selector};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

const EXE: &str = "AssetRipper.GUI.Free";
const RELEASE: &str = "https://github.com/AssetRipper/AssetRipper/releases/download/2.0.0/AssetRipper_linux_x64.tar.xz";
const SHA256: &str = "6f5d4352d36795b944243eb3ec790ec37dbca6d6756e52605bc8616e042d384e";
const COLLECTIONS: [&str; 3] = ["level0", "resources.assets", "sharedassets0.assets"];
const INPUTS: &[&str] = &[
    "Mechabellum.exe",
    "GameAssembly.dll",
    "UnityPlayer.dll",
    "baselib.dll",
    "Mechabellum_Data/app.info",
    "Mechabellum_Data/boot.config",
    "Mechabellum_Data/globalgamemanagers",
    "Mechabellum_Data/globalgamemanagers.assets",
    "Mechabellum_Data/globalgamemanagers.assets.resS",
    "Mechabellum_Data/level0",
    "Mechabellum_Data/level0.resS",
    "Mechabellum_Data/resources.assets",
    "Mechabellum_Data/sharedassets0.assets",
    "Mechabellum_Data/il2cpp_data/Metadata/global-metadata.dat",
];

fn link(source: &Path, target: &Path) -> Result<()> {
    fs::create_dir_all(target.parent().ok_or("missing target directory")?)?;
    if fs::hard_link(source, target).is_err() {
        fs::copy(source, target).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", source.display()))
        })?;
    }
    Ok(())
}

fn binary() -> Result<PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
        .ok_or("set XDG_CACHE_HOME or HOME to locate the AssetRipper cache")?
        .join("tactibellum");
    let installed = cache.join("assetripper-2.0.0");
    if installed.join(EXE).is_file() {
        return Ok(installed.join(EXE));
    }
    fs::create_dir_all(&cache)?;
    let staging = tempfile::tempdir_in(&cache)?;
    let archive = staging.path().join("release.tar.xz");
    io::copy(
        &mut ureq::get(RELEASE).call()?.body_mut().as_reader(),
        &mut File::create(&archive)?,
    )?;
    let mut hash = HashReader::<Sha256, _>::new(File::open(&archive)?);
    io::copy(&mut hash, &mut io::sink())?;
    if hex::encode(hash.finalize()) != SHA256 {
        return Err("AssetRipper release checksum mismatch".into());
    }
    let unpacked = staging.path().join("unpacked");
    fs::create_dir(&unpacked)?;
    if !Command::new("tar")
        .arg("-xJf")
        .arg(&archive)
        .arg("-C")
        .arg(&unpacked)
        .status()?
        .success()
    {
        return Err("could not unpack AssetRipper".into());
    }
    if !unpacked.join(EXE).is_file() {
        return Err("AssetRipper release does not contain its executable".into());
    }
    if let Err(error) = fs::rename(&unpacked, &installed)
        && !installed.join(EXE).is_file()
    {
        return Err(error.into());
    }
    Ok(installed.join(EXE))
}

struct Server {
    process: Child,
    scope: Option<String>,
    base: String,
    agent: ureq::Agent,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(scope) = &self.scope {
            let _ = Command::new("systemctl")
                .args(["--user", "stop", scope])
                .output();
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    fn start(executable: &Path, folder: &Path, log: File) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let scoped = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .any(|path| path.join("systemd-run").is_file());
        if !scoped {
            return Err(io::Error::other(
                "systemd-run is required to cap AssetRipper's memory; run the export on a systemd host",
            )
            .into());
        }
        let scope = scoped.then(|| {
            format!(
                "tactibellum-assetripper-{}-{port}.scope",
                std::process::id()
            )
        });
        let mut command = if let Some(scope) = &scope {
            let mut command = Command::new("systemd-run");
            command
                .args([
                    "--user",
                    "--scope",
                    "-q",
                    "-p",
                    "MemoryMax=8G",
                    "-p",
                    "MemorySwapMax=0",
                    "--unit",
                    scope,
                ])
                .arg(executable);
            command
        } else {
            Command::new(executable)
        };
        let process = command
            .args(["--headless", "--port", &port.to_string()])
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let mut server = Self {
            process,
            scope,
            base: format!("http://127.0.0.1:{port}"),
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(3600)))
                .proxy(None)
                .build()
                .into(),
        };
        for _ in 0..120 {
            if let Some(status) = server.process.try_wait()? {
                return Err(format!(
                    "AssetRipper exited during startup ({status}); see assetripper.log"
                )
                .into());
            }
            if server
                .agent
                .get(format!("{}/openapi.json", server.base))
                .call()
                .is_ok()
            {
                return Ok(server);
            }
            thread::sleep(Duration::from_secs(1));
        }
        Err("AssetRipper startup timed out; see assetripper.log".into())
    }

    fn get(&self, route: &str) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.agent
            .get(format!("{}{route}", self.base))
            .call()?
            .body_mut()
            .as_reader()
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn page(&self, route: &str) -> Result<Html> {
        Ok(Html::parse_document(&String::from_utf8(self.get(route)?)?))
    }
}

struct Object {
    class: String,
    name: String,
    id: String,
    route: String,
}

fn objects(server: &Server, collection: &str, route: &str) -> Result<Vec<Object>> {
    let page = server.page(route)?;
    let rows = Selector::parse("tr").expect("valid row selector");
    let cells = Selector::parse("td").expect("valid cell selector");
    let links = Selector::parse("a[href]").expect("valid link selector");
    let text = |cell: scraper::ElementRef<'_>| cell.text().collect::<String>().trim().to_owned();
    let mut candidates = Vec::new();
    for row in page.select(&rows) {
        let fields: Vec<_> = row.select(&cells).collect();
        if let [id, kind, object] = fields.as_slice()
            && text(*kind) == "MonoBehaviour"
        {
            let link = object
                .select(&links)
                .next()
                .and_then(|a| a.value().attr("href"))
                .ok_or("MonoBehaviour has no object link")?;
            candidates.push((text(*id), link));
        }
    }

    // Work in bounded batches and keep collection order for duplicate names.
    let mut found = Vec::new();
    for batch in candidates.chunks(32) {
        let batch = thread::scope(|scope| {
            let workers: Vec<_> = batch
                .chunks(4)
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .filter_map(|(id, link)| {
                                read_object(server, collection, id, link).transpose()
                            })
                            .collect::<Result<Vec<_>>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("object worker panicked"))
                .collect::<Result<Vec<_>>>()
        })?;
        found.extend(batch.into_iter().flatten());
    }
    eprintln!("Enumerated {collection}: {} objects", found.len());
    Ok(found)
}

fn read_object(server: &Server, collection: &str, id: &str, link: &str) -> Result<Option<Object>> {
    let page = server.page(link)?;
    let rows = Selector::parse("tr").expect("valid row selector");
    let cells = Selector::parse("td, th").expect("valid cell selector");
    let links = Selector::parse("a[href]").expect("valid link selector");
    let mut fields = HashMap::new();
    for row in page.select(&rows) {
        let cells: Vec<_> = row.select(&cells).collect();
        if let [key, value] = cells.as_slice() {
            fields.insert(key.text().collect::<String>().trim().to_owned(), *value);
        }
    }
    let (Some(namespace), Some(class)) = (fields.get("Namespace"), fields.get("Class Name")) else {
        eprintln!("Skipping {collection} path ID {id}: unresolved script type");
        return Ok(None);
    };
    let class = format!(
        "{}.{}",
        namespace.text().collect::<String>().trim(),
        class.text().collect::<String>().trim()
    );
    let language = class == "I2.Loc.LanguageSourceAsset";
    if !(language || class.starts_with("GameRiver.") && !class.starts_with("GameRiver.Client.")) {
        return Ok(None);
    }
    let json_route = |route: &str| -> Result<String> {
        let (_, query) = route.split_once('?').ok_or("missing asset query")?;
        Ok(format!("/Assets/Json?{query}"))
    };
    let route = json_route(link)?;
    let object: Value = serde_json::from_slice(&server.get(&route)?)?;
    let mut name = object["m_Name"]
        .as_str()
        .ok_or("missing m_Name")?
        .to_owned();
    if name.is_empty()
        && let Some(owner) = fields
            .get("GameObject")
            .and_then(|cell| cell.select(&links).next())
            .and_then(|a| a.value().attr("href"))
    {
        let owner: Value = serde_json::from_slice(&server.get(&json_route(owner)?)?)?;
        name = owner["m_Name"]
            .as_str()
            .ok_or("missing GameObject m_Name")?
            .to_owned();
    }
    Ok(
        (!language || name == "I2LanguagesForConfigData").then(|| Object {
            class,
            name,
            id: id.into(),
            route,
        }),
    )
}

fn write_objects(server: &Server, out: &Path) -> Result<usize> {
    let page = server.page("/Bundles/View?Path=%7B%22P%22%3A%5B%5D%7D")?;
    let links =
        Selector::parse("a[href^='/Collections/View?Path=']").expect("valid collection selector");
    let collections: HashMap<_, _> = page
        .select(&links)
        .filter_map(|a| Some((a.text().collect::<String>(), a.value().attr("href")?)))
        .collect();
    let sanitize = regex::Regex::new(r"[^A-Za-z0-9_.-]+")?;
    let mut written = HashSet::new();
    for collection in COLLECTIONS {
        let route = collections
            .get(collection)
            .ok_or_else(|| format!("missing collection {collection}"))?;
        let objects = objects(server, collection, route)?;
        let mut counts = HashMap::new();
        for object in &objects {
            *counts.entry(object.class.as_str()).or_insert(0) += 1;
        }
        let directory = Path::new(collection.trim_end_matches(".assets"));
        for object in &objects {
            let short = object
                .class
                .rsplit('.')
                .next()
                .ok_or("missing class name")?;
            let mut path = if object.class == "GameRiver.ConfigDataContainer" {
                PathBuf::from("config-data-container.json")
            } else if counts[object.class.as_str()] == 1 {
                directory.join(format!("{short}.json"))
            } else {
                let name = sanitize.replace_all(&object.name, "_");
                let name: &str = if name.is_empty() { &object.id } else { &name };
                directory.join(short).join(format!("{name}.json"))
            };
            if written.contains(&path) {
                let stem = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .ok_or("missing filename")?;
                path.set_file_name(format!("{stem}_{}.json", object.id));
            }
            let target = out.join(&path);
            fs::create_dir_all(target.parent().ok_or("missing export parent")?)?;
            fs::write(target, server.get(&object.route)?)?;
            written.insert(path);
        }
    }
    if !written.contains(Path::new("config-data-container.json")) {
        return Err("export has no ConfigDataContainer".into());
    }
    Ok(written.len())
}

pub(crate) fn run(game: &Path, out: &Path, executable: Option<PathBuf>) -> Result<()> {
    let executable = executable.map_or_else(binary, Ok)?;
    let workspace = tempfile::tempdir()?;
    let input = workspace.path().join("game");
    for relative in INPUTS {
        link(&game.join(relative), &input.join(relative))?;
    }
    let version_pattern = regex::bytes::Regex::new(r"\b[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+\b")?;
    let managers = fs::read(input.join("Mechabellum_Data/globalgamemanagers"))?;
    let version = std::str::from_utf8(
        version_pattern
            .find(&managers)
            .ok_or("game version missing")?
            .as_bytes(),
    )?;
    fs::create_dir_all(out)?;
    if fs::read_dir(out)?.next().is_some() {
        return Err("export directory must be empty".into());
    }
    let tool = workspace.path().join("tool");
    link(&executable, &tool.join(EXE))?;
    for entry in fs::read_dir(executable.parent().ok_or("missing AssetRipper directory")?)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "so") {
            link(
                &path,
                &tool.join(path.file_name().ok_or("missing library filename")?),
            )?;
        }
    }
    let server = Server::start(
        &tool.join(EXE),
        &tool,
        File::create(out.join("assetripper.log"))?,
    )?;
    eprintln!(
        "Loading game build {version}; see {}",
        out.join("assetripper.log").display()
    );
    io::copy(
        &mut server
            .agent
            .post(format!("{}/LoadFolder", server.base))
            .send_form([("Path", input.to_str().ok_or("non-UTF-8 input path")?)])?
            .body_mut()
            .as_reader(),
        &mut io::sink(),
    )?;
    let count = write_objects(&server, out)?;
    fs::write(
        out.join("manifest.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({"version": version, "objects": count}))?
        ),
    )?;
    eprintln!("Exported {count} objects for {version}");
    Ok(())
}
