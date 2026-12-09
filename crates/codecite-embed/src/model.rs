//! The pinned model and its cache. Each file is fetched by plain HTTPS from
//! one Hugging Face commit, checked against the sha256 in [`MODEL`], and kept
//! at `<cache>/<sha256>/<name>`. Every load hashes the cached bytes again, so
//! a file changed on disk is fetched again rather than run.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::{Embedder, Error, Result, hex};

/// One file of a pinned model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    /// The file's path in the model repository, such as `tokenizer.json`.
    pub name: &'static str,
    /// The lowercase hex sha256 of its bytes.
    pub sha256: &'static str,
}

/// A model pinned to one commit of a Hugging Face repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelSpec {
    /// The repository, such as `BAAI/bge-small-en-v1.5`.
    pub repo: &'static str,
    /// The full 40-hex commit the files are fetched from.
    pub commit: &'static str,
    /// The files the model needs, each with its sha256.
    pub files: &'static [ModelFile],
    /// The length of an embedding.
    pub dim: usize,
    /// The most tokens the model reads; longer texts are truncated.
    pub max_tokens: usize,
}

impl ModelSpec {
    /// Where `file` is downloaded from: its path at the pinned commit, never
    /// at a branch.
    pub fn url(&self, file: &ModelFile) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.commit, file.name
        )
    }
}

/// bge-small-en-v1.5 at the commit codecite was built and measured with.
pub const MODEL: ModelSpec = ModelSpec {
    repo: "BAAI/bge-small-en-v1.5",
    commit: "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a",
    files: &[
        ModelFile {
            name: "config.json",
            sha256: "094f8e891b932f2000c92cfc663bac4c62069f5d8af5b5278c4306aef3084750",
        },
        ModelFile {
            name: "tokenizer.json",
            sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
        },
        ModelFile {
            name: "model.safetensors",
            sha256: "3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad",
        },
    ],
    dim: 384,
    max_tokens: 512,
};

/// The name stored beside every vector: the model and the first seven hex
/// digits of its commit, so vectors from another revision are never mixed.
pub const MODEL_ID: &str = "bge-small-en-v1.5@5c38ec7";

/// The largest model file a fetch should accept: 256 MiB. The weights are
/// 127 MiB.
pub const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;

/// Loads the pinned model from `cache_dir`, fetching any file that isn't
/// cached (or no longer hashes to its pin) with `fetch`, which takes a URL
/// and returns the bytes it serves. A fetched file is cached only when its
/// sha256 matches; a mismatch stops the load naming both hashes.
///
/// Pass `<cache dir>/codecite/models` and a `fetch` built on
/// `codecite_index::download` with [`MAX_FILE_SIZE`]. Once every file is
/// cached, loading makes no request.
pub fn load(cache_dir: &Path, fetch: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Embedder> {
    load_noting(cache_dir, fetch, &|_, _| {})
}

/// [`load`], calling `stale` with the path and pinned sha256 of each cached
/// file that no longer hashes to its pin, before it is fetched again, so
/// the caller can say why a warm cache made a request.
pub fn load_noting(
    cache_dir: &Path,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>>,
    stale: &dyn Fn(&Path, &str),
) -> Result<Embedder> {
    let mut files = fetch_files_noting(&MODEL, cache_dir, fetch, stale)?;
    let mut take = |name: &str| {
        let i = MODEL.files.iter().position(|f| f.name == name);
        std::mem::take(&mut files[i.unwrap_or_else(|| unreachable!("MODEL pins {name}"))])
    };
    let (config, tokenizer, weights) = (
        take("config.json"),
        take("tokenizer.json"),
        take("model.safetensors"),
    );
    Embedder::new(&MODEL, &config, &tokenizer, weights)
}

/// Each of `spec`'s files, in order: from the cache when its bytes there
/// still hash to the pin, else from `fetch` and then cached.
#[cfg(test)]
fn fetch_files(
    spec: &ModelSpec,
    cache_dir: &Path,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<Vec<Vec<u8>>> {
    fetch_files_noting(spec, cache_dir, fetch, &|_, _| {})
}

/// [`fetch_files`], calling `stale` for each cached file that no longer
/// hashes to its pin, before fetching it again.
pub(crate) fn fetch_files_noting(
    spec: &ModelSpec,
    cache_dir: &Path,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>>,
    stale: &dyn Fn(&Path, &str),
) -> Result<Vec<Vec<u8>>> {
    spec.files
        .iter()
        .map(|file| {
            debug_assert!(is_sha256(file.sha256), "{file:?}");
            let dir = cache_dir.join(file.sha256);
            let path = dir.join(file.name);
            match read_cached(&path, file.sha256)? {
                Cached::Matches(bytes) => return Ok(bytes),
                Cached::Changed => stale(&path, file.sha256),
                Cached::Missing => {}
            }
            let url = spec.url(file);
            let bytes = fetch(&url).map_err(|e| Error::Fetch {
                file: file.name.to_owned(),
                url: url.clone(),
                source: Box::new(e),
            })?;
            let actual = hex(&Sha256::digest(&bytes));
            if actual != file.sha256 {
                return Err(Error::Mismatch {
                    file: file.name.to_owned(),
                    url,
                    expected: file.sha256.to_owned(),
                    actual,
                });
            }
            keep(&dir, &path, &bytes)?;
            Ok(bytes)
        })
        .collect()
}

/// Whether `s` is 64 lowercase hex digits, so it is safe as a directory name.
fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What the cache holds for one file.
enum Cached {
    /// Nothing.
    Missing,
    /// A file that no longer hashes to its pin, as after a truncated write
    /// or a change on disk.
    Changed,
    /// The pinned bytes.
    Matches(Vec<u8>),
}

/// What the cache holds at `path` for the file pinned to `sha256`. A file
/// past [`MAX_FILE_SIZE`] is never read whole.
fn read_cached(path: &Path, sha256: &str) -> Result<Cached> {
    let cache_error = |source| Error::Cache {
        path: path.to_owned(),
        source,
    };
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Cached::Missing),
        Err(source) => return Err(cache_error(source)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(cache_error)?;
    let fits = bytes.len() as u64 <= MAX_FILE_SIZE;
    Ok(if fits && hex(&Sha256::digest(&bytes)) == sha256 {
        Cached::Matches(bytes)
    } else {
        Cached::Changed
    })
}

/// Writes `bytes` to `path` in the private directory `dir`, under a
/// temporary name first, so a crash or a concurrent run never leaves a
/// partial file where a load would read it.
fn keep(dir: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let cache_error = |path: &Path| {
        let path = path.to_owned();
        move |source| Error::Cache { path, source }
    };
    private_dir(dir).map_err(cache_error(dir))?;
    let mut file = tempfile::Builder::new()
        .prefix(".download-")
        .tempfile_in(dir)
        .map_err(cache_error(dir))?;
    file.write_all(bytes).map_err(cache_error(file.path()))?;
    file.persist(path).map_err(|e| cache_error(path)(e.error))?;
    Ok(())
}

/// Creates `dir` and any missing parents, readable only by the user.
fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    fn sha256(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    /// A stand-in for the network: serves fixed bytes per URL and counts
    /// requests.
    #[derive(Default)]
    struct Server {
        routes: HashMap<String, Vec<u8>>,
        requests: RefCell<Vec<String>>,
    }

    impl Server {
        fn fetch(&self, url: &str) -> Result<Vec<u8>> {
            self.requests.borrow_mut().push(url.to_owned());
            self.routes.get(url).cloned().ok_or_else(|| {
                Error::download(io::Error::new(io::ErrorKind::NotFound, "404 Not Found"))
            })
        }

        fn requests(&self) -> usize {
            self.requests.borrow().len()
        }
    }

    /// A two-file model whose pins match `files`, and a server serving them.
    fn model(files: &[(&'static str, &[u8])]) -> (ModelSpec, Server) {
        let pinned: Vec<ModelFile> = files
            .iter()
            .map(|(name, bytes)| ModelFile {
                name,
                sha256: Box::leak(sha256(bytes).into_boxed_str()),
            })
            .collect();
        let spec = ModelSpec {
            repo: "test/model",
            commit: "0123456789abcdef0123456789abcdef01234567",
            files: Box::leak(pinned.into_boxed_slice()),
            dim: 4,
            max_tokens: 8,
        };
        let mut server = Server::default();
        for (file, (_, bytes)) in spec.files.iter().zip(files) {
            server.routes.insert(spec.url(file), bytes.to_vec());
        }
        (spec, server)
    }

    const FILES: &[(&str, &[u8])] = &[
        ("config.json", b"{\"dim\": 4}"),
        ("model.safetensors", b"weights weights weights"),
    ];

    /// Every regular file under `dir`.
    fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .flat_map(|e| {
                let path = e.path();
                if path.is_dir() {
                    files_under(&path)
                } else {
                    vec![path]
                }
            })
            .collect()
    }

    #[test]
    fn the_pin_is_a_commit_and_sha256s_never_a_branch() {
        let is_hex = |s: &str, n| {
            s.len() == n
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        assert!(is_hex(MODEL.commit, 40), "{}", MODEL.commit);
        for file in MODEL.files {
            assert!(is_hex(file.sha256, 64), "{file:?}");
            let url = MODEL.url(file);
            assert!(url.starts_with("https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/"), "{url}");
        }
        assert_eq!(
            MODEL_ID,
            format!("bge-small-en-v1.5@{}", &MODEL.commit[..7])
        );
        assert_eq!((MODEL.dim, MODEL.max_tokens), (384, 512));
        // `load` takes these three by name.
        let mut names: Vec<_> = MODEL.files.iter().map(|f| f.name).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["config.json", "model.safetensors", "tokenizer.json"]
        );
    }

    #[test]
    fn files_are_fetched_checked_and_cached_by_hash() {
        let (spec, server) = model(FILES);
        let cache = tempfile::tempdir().unwrap();

        let files = fetch_files(&spec, cache.path(), &|url| server.fetch(url)).unwrap();
        assert_eq!(files, vec![FILES[0].1.to_vec(), FILES[1].1.to_vec()]);
        for (file, (name, bytes)) in spec.files.iter().zip(FILES) {
            let cached = cache.path().join(file.sha256).join(name);
            assert_eq!(fs::read(cached).unwrap(), *bytes);
        }
        assert_eq!(server.requests(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn cache_directories_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let (spec, server) = model(FILES);
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("codecite").join("models");

        fetch_files(&spec, &cache, &|url| server.fetch(url)).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&cache), 0o700);
        assert_eq!(mode(&cache.join(spec.files[0].sha256)), 0o700);
    }

    #[test]
    fn a_tampered_file_stops_with_both_hashes() {
        let (spec, mut server) = model(FILES);
        let url = spec.url(&spec.files[1]);
        let mut tampered = FILES[1].1.to_vec();
        tampered[0] ^= 1;
        server.routes.insert(url.clone(), tampered.clone());
        let cache = tempfile::tempdir().unwrap();

        let err = fetch_files(&spec, cache.path(), &|url| server.fetch(url)).unwrap_err();
        let message = err.to_string();
        let Error::Mismatch {
            file,
            expected,
            actual,
            ..
        } = &err
        else {
            panic!("{err:?}");
        };
        assert_eq!(file, "model.safetensors");
        assert_eq!(expected, spec.files[1].sha256);
        assert_eq!(actual, &sha256(&tampered));
        assert!(message.contains(spec.files[1].sha256), "{message}");
        assert!(message.contains(&sha256(&tampered)), "{message}");
        assert!(message.contains(&url), "{message}");
        // The good file before it may be cached; the tampered one is not,
        // under either hash.
        let cached = files_under(cache.path());
        assert!(
            cached.iter().all(|p| !p.ends_with("model.safetensors")),
            "{cached:?}"
        );
    }

    #[test]
    fn a_second_load_makes_no_request() {
        let (spec, server) = model(FILES);
        let cache = tempfile::tempdir().unwrap();
        fetch_files(&spec, cache.path(), &|url| server.fetch(url)).unwrap();
        assert_eq!(server.requests(), 2);

        let offline = |_: &str| -> Result<Vec<u8>> { panic!("no request after the first fetch") };
        let files = fetch_files(&spec, cache.path(), &offline).unwrap();
        assert_eq!(files[1], FILES[1].1);
        assert_eq!(server.requests(), 2);
    }

    #[test]
    fn a_cached_file_that_no_longer_matches_is_reported_before_it_is_fetched() {
        let (spec, server) = model(FILES);
        let cache = tempfile::tempdir().unwrap();
        let stale = RefCell::new(Vec::new());
        let note = |path: &Path, sha256: &str| {
            stale
                .borrow_mut()
                .push((path.to_owned(), sha256.to_owned()))
        };
        fetch_files_noting(&spec, cache.path(), &|url| server.fetch(url), &note).unwrap();
        // A first fetch of a missing file is no news.
        assert!(stale.borrow().is_empty());

        let weights = cache
            .path()
            .join(spec.files[1].sha256)
            .join("model.safetensors");
        fs::write(&weights, &FILES[1].1[..5]).unwrap();
        fetch_files_noting(&spec, cache.path(), &|url| server.fetch(url), &note).unwrap();
        assert_eq!(
            *stale.borrow(),
            [(weights.clone(), spec.files[1].sha256.to_owned())]
        );
        assert_eq!(fs::read(&weights).unwrap(), FILES[1].1);
    }

    #[test]
    fn a_truncated_cached_file_is_fetched_again() {
        let (spec, server) = model(FILES);
        let cache = tempfile::tempdir().unwrap();
        fetch_files(&spec, cache.path(), &|url| server.fetch(url)).unwrap();
        let weights = cache
            .path()
            .join(spec.files[1].sha256)
            .join("model.safetensors");
        fs::write(&weights, &FILES[1].1[..5]).unwrap();

        let files = fetch_files(&spec, cache.path(), &|url| server.fetch(url)).unwrap();
        assert_eq!(files[1], FILES[1].1);
        assert_eq!(fs::read(&weights).unwrap(), FILES[1].1);
        assert_eq!(
            server.requests.borrow().last().unwrap(),
            &spec.url(&spec.files[1])
        );
        assert_eq!(server.requests(), 3);
    }

    #[test]
    fn a_missing_cache_directory_is_created() {
        let (spec, server) = model(FILES);
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("not").join("there").join("yet");

        let files = fetch_files(&spec, &cache, &|url| server.fetch(url)).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files_under(&cache).len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn an_unwritable_cache_names_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let (spec, server) = model(FILES);
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
        // Root ignores directory permissions, so the test means nothing there.
        if fs::write(locked.join("probe"), b"").is_ok() {
            return;
        }
        let cache = locked.join("models");

        let err = fetch_files(&spec, &cache, &|url| server.fetch(url)).unwrap_err();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(err, Error::Cache { .. }), "{err:?}");
        let message = err.to_string();
        assert!(message.contains(&cache.display().to_string()), "{message}");
    }

    #[test]
    fn a_failed_download_names_the_file_and_url() {
        let (spec, mut server) = model(FILES);
        server.routes.clear();
        let cache = tempfile::tempdir().unwrap();

        let err = fetch_files(&spec, cache.path(), &|url| server.fetch(url)).unwrap_err();
        assert!(
            matches!(&err, Error::Fetch { file, .. } if file == "config.json"),
            "{err:?}"
        );
        assert!(err.to_string().contains(&spec.url(&spec.files[0])), "{err}");
        assert!(files_under(cache.path()).is_empty());
    }
}
