//! Types shared by the PF host and the isolated, file-less typesetting worker.
mod limits;
use crate::diagnostic::io_message;
use crate::{ir::Point, loader::Assets};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_bytes::ByteBuf;
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Job {
    pub file: String,
    pub inputs: BTreeMap<String, Vec<u8>>,
    pub params: BTreeMap<String, String>,
    pub size: Option<(i64, i64)>,
}

// Fonts belong to the document's font book, never its readable file set.
#[derive(Serialize, Deserialize)]
enum Request {
    Fragment(Job),
    Document(Job, Vec<ByteBuf>),
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Output {
    pub width: i64,
    pub height: i64,
    pub baseline: Option<i64>,
    #[serde(with = "serde_bytes")]
    pub pdf: Vec<u8>,
}

const CAP: usize = 64 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
type Reply<T = Output> = Result<T, String>;

fn respond<T: Serialize>(reply: Reply<T>) -> Result<(), String> {
    serde_cbor::to_writer(io::stdout().lock(), &reply).map_err(|e| e.to_string())
}

pub fn worker() -> Result<(), String> {
    limits::constrain()?;
    let mut raw = Vec::new();
    io::stdin()
        .lock()
        .take((CAP + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(io_message)?;
    if raw.len() > CAP {
        return Err("typesetting input exceeds the size limit".into());
    }
    let request = serde_cbor::from_slice(&raw).map_err(|e| e.to_string())?;
    drop(raw);
    match request {
        Request::Fragment(job) => respond(crate::typeset::layout(&job)),
        Request::Document(job, fonts) => {
            respond(crate::typeset::document(&job, fonts).map(ByteBuf::from))
        }
    }
}

fn isolated<T: DeserializeOwned>(exe: &Path, request: Request, budget: Duration) -> Reply<T> {
    let input = serde_cbor::to_vec(&request).map_err(|e| e.to_string())?;
    drop(request);
    if input.len() > CAP {
        return Err("typesetting message exceeds the size limit".into());
    }
    let mut child = Command::new(exe)
        .arg("--internal-typeset")
        .env_clear()
        .env("RAYON_NUM_THREADS", "2")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start the typesetting worker: {}", io_message(e)))?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let start = Instant::now();
    thread::scope(|scope| -> Reply<T> {
        let sender = scope.spawn(move || stdin.write_all(&input));
        let receiver = scope.spawn(move || {
            let mut data = Vec::new();
            stdout.take((CAP + 1) as u64).read_to_end(&mut data)?;
            Ok::<_, io::Error>(data)
        });
        let errors = scope.spawn(move || {
            let mut msg = String::new();
            let _ = stderr.take(4096).read_to_string(&mut msg);
            msg
        });
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() < budget => thread::sleep(Duration::from_millis(10)),
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(result
                        .err()
                        .map_or_else(|| "typesetting timed out".to_string(), io_message));
                }
            }
        };
        let data = receiver
            .join()
            .map_err(|_| "could not read the typesetting result")?
            .map_err(io_message)?;
        if data.len() > CAP {
            return Err("typesetting output exceeds the size limit".into());
        }
        if !status.success() {
            return Err(format!(
                "typesetting worker failed ({status}): {}",
                errors.join().unwrap_or_default().trim()
            ));
        }
        sender
            .join()
            .map_err(|_| "could not send the typesetting input snapshot")?
            .map_err(io_message)?;
        // The bounded PDF importer checks the page against the returned metrics.
        serde_cbor::from_slice(&data).map_err(|e| format!("invalid typesetting result: {e}"))?
    })
}

fn snapshot(
    file: &Path,
    inputs: &[PathBuf],
    assets: &mut Assets,
    mut bytes: usize,
) -> Result<Job, String> {
    let path = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let mut files = BTreeMap::new();
    for name in std::iter::once(file).chain(inputs.iter().map(PathBuf::as_path)) {
        let data = assets.read(name)?;
        bytes = bytes
            .checked_sub(data.len())
            .ok_or("typesetting input exceeds the size limit")?;
        files.insert(path(name), data.to_vec());
    }
    Ok(Job {
        file: path(file),
        inputs: files,
        params: BTreeMap::new(),
        size: None,
    })
}

pub(crate) struct Layouts {
    pub(crate) executable: PathBuf,
    remaining_jobs: usize,
    remaining: Duration,
    bytes: usize,
}

impl Layouts {
    pub(crate) fn new() -> Result<Self, String> {
        Ok(Self {
            executable: std::env::current_exe().map_err(io_message)?,
            remaining_jobs: 128,
            remaining: Duration::from_secs(60),
            bytes: 2 * CAP,
        })
    }
    pub(crate) fn document(
        &mut self,
        file: &Path,
        inputs: &[PathBuf],
        assets: &mut Assets,
        fonts: Vec<ByteBuf>,
    ) -> Result<Vec<u8>, String> {
        let remaining = fonts
            .iter()
            .try_fold(CAP, |n, font| n.checked_sub(font.len()))
            .ok_or("typesetting input exceeds the size limit")?;
        let job = snapshot(file, inputs, assets, remaining)?;
        let pdf: ByteBuf =
            self.request(Request::Document(job, fonts), |pdf: &ByteBuf| pdf.len())?;
        Ok(pdf.into_vec())
    }

    fn request<T: DeserializeOwned>(
        &mut self,
        req: Request,
        size: impl FnOnce(&T) -> usize,
    ) -> Reply<T> {
        if self.remaining_jobs == 0 || self.remaining.is_zero() {
            return Err("job exceeds the typesetting request limit".into());
        }
        let start = Instant::now();
        let output = isolated(&self.executable, req, self.remaining.min(TIMEOUT))?;
        self.remaining = self.remaining.saturating_sub(start.elapsed());
        self.bytes = self
            .bytes
            .checked_sub(size(&output))
            .ok_or("typesetting results exceed the cache limit")?;
        self.remaining_jobs -= 1;
        Ok(output)
    }

    pub(super) fn run(
        &mut self,
        file: &Path,
        size: Option<Point>,
        params: &[(String, String)],
        inputs: &[PathBuf],
        assets: &mut Assets,
    ) -> Reply {
        let mut job = snapshot(file, inputs, assets, CAP)?;
        job.size = size;
        job.params.extend(params.iter().cloned());
        let output = self.request(Request::Fragment(job), |out: &Output| out.pdf.len())?;
        let measured = (output.width, output.height);
        if size.is_some_and(|fixed| fixed != measured) {
            return Err("typeset dimensions differ from the requested fixed size".into());
        }
        Ok(output)
    }
}
