//! CLI arguments, project execution and result reporting.
mod selection;

use crate::{
    artwork::{self, Target},
    delivery::{Plan, Request},
    diagnostic::{Diagnostic, Position},
    eval::Prepared,
    ir::DesignView,
    loader,
    naming::escape,
    project::Project,
    publish,
    variable::{MAX_RECORD_BYTES, Record},
};
use clap::{Args, Parser, Subcommand, ValueEnum};
use selection::{Output, Selection};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    name = "prtm",
    version,
    about = "Printarium - design print products with PF and PM"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Check all PF inputs, imports and PM declarations
    Check(Job),
    /// Export the selected files or a review view
    Build {
        #[command(flatten)]
        job: Job,
        #[command(flatten)]
        options: Options,
    },
    /// Run the PF and PM language server on standard input and output
    Lsp,
}
#[derive(Args)]
struct Job {
    /// PF file or PM project. Omit for the current directory's Printarium.pm
    file: Option<PathBuf>,
    /// Select one project entry
    #[arg(long)]
    entry: Option<String>,
    /// Write one structured result on stdout
    #[arg(long)]
    json: bool,
}
#[derive(Clone, Copy, ValueEnum)]
enum View {
    Proof,
    Artwork,
    Tool,
    Plates,
    Softproof,
    Model,
    Textures,
    Svg,
}
#[derive(Args)]
struct Options {
    /// Check the plan without publishing
    #[arg(long)]
    plan: bool,
    /// Select one named export
    #[arg(long, value_name = "NAME")]
    export: Option<String>,
    /// Export a review view. With --export, proof renders the actual PDF pages
    #[arg(long)]
    view: Option<View>,
    /// Named PM profile for --view softproof
    #[arg(long, value_name = "KEY")]
    profile: Option<String>,
    /// Output directory or ZIP archive
    #[arg(long)]
    out: Option<PathBuf>,
    /// Local JSON object for one variable print record
    #[arg(long)]
    record: Option<PathBuf>,
}

fn review(
    view: View,
    design: DesignView<'_>,
    resources: &mut crate::graphics::Resources,
    project: &Project,
    profile: Option<&str>,
) -> Result<artwork::Review, String> {
    let material = design.materials();
    if material.is_empty() && matches!(view, View::Model | View::Tool | View::Textures) {
        return Err("this view requires a material part".into());
    }
    match view {
        View::Proof => artwork::build(design, resources, Target::Proof),
        View::Artwork => artwork::build(design, resources, Target::Artwork),
        View::Svg => artwork::build(design, resources, Target::Svg),
        View::Plates => artwork::separate(design.parts, resources),
        View::Textures => crate::textures::build(material, resources),
        View::Model => Ok((crate::model::build(material, resources)?, Value::Null)),
        View::Tool => {
            let files = material
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    Ok::<_, String>((format!("{}-tool.pdf", p.label(i)), crate::dieline::pdf(p)?))
                })
                .collect::<Result<_, _>>()?;
            Ok((files, Value::Null))
        }
        View::Softproof => {
            let job = project.profile(profile.ok_or("softproof needs --profile KEY")?)?;
            job.preview(design.parts, resources)
        }
    }
}

fn read_record(path: &Path) -> Result<Record, String> {
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_RECORD_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| "cannot read local record")?;
    Ok(Record::new(bytes))
}

fn run(
    job: Job,
    build: Option<Options>,
    result: &mut Value,
    active: &mut String,
) -> Result<(), Diagnostic> {
    let project = Project::open(job.file)?;
    let key = job.entry.as_deref();
    let selection = Selection::new(&project, key, build.as_ref())?;
    result["entries"] = selection
        .entries
        .iter()
        .map(|(e, _)| {
            let file = e.file.strip_prefix(&project.root).unwrap_or(&e.file);
            json!({"key":e.key,"file":file.to_string_lossy().replace('\\',"/")})
        })
        .collect();
    let Some(opt) = build else {
        for (entry, _) in selection.entries {
            active.clone_from(&entry.key);
            let program = loader::load(&entry.file, Some(&project.root))?;
            project.check(entry, &program)?;
            if !job.json {
                println!("{}: check passed", entry.file.display());
            }
        }
        result["exports"] = json!(selection.exports);
        return Ok(());
    };

    let (out, owner) = selection.destination(&project, key, &opt)?;
    let record = opt.record.as_deref().map(read_record).transpose()?;
    let mut plan = Plan::new(opt.plan);
    let mut inputs = project.inputs.clone();
    inputs.extend(opt.record);
    let single = selection.entries.len() == 1;
    for (entry, declared) in selection.entries {
        active.clone_from(&entry.key);
        let program = loader::load(&entry.file, Some(&project.root))?;
        let Prepared {
            design,
            groups,
            mut resources,
            inputs: used,
        } = project.prepare(entry, &program, record.as_ref())?;
        let design = DesignView {
            parts: &design,
            groups: &groups,
        };
        if let Output::Review(view) = selection.target {
            let review = review(
                view,
                design,
                &mut resources,
                &project,
                opt.profile.as_deref(),
            )?;
            let prefix = if single {
                String::new()
            } else {
                format!("{}/", escape(&entry.key))
            };
            plan.review(&entry.key, view.name(), prefix, review);
        } else {
            let exports = declared.unwrap_or_else(|| {
                crate::delivery::defaults(
                    entry,
                    design,
                    project.entries.len() > 1,
                    opt.export.as_deref(),
                )
            });
            plan.produce(
                &project,
                entry,
                design,
                &mut resources,
                Request {
                    exports,
                    record: record.as_ref(),
                },
            )?;
        }
        inputs.extend(used);
        inputs.extend(resources.paths().map(ToOwned::to_owned));
    }
    let (files, details) = plan.package(
        opt.export.as_deref(),
        matches!(selection.target, Output::ExportProof),
    )?;
    inputs.sort();
    inputs.dedup();
    result["root"] = json!(out);
    result["changes"] =
        publish::publish(&out, &owner, &inputs, &files, opt.plan).map_err(|e| e.to_string())?;
    result["published"] = json!(!opt.plan);
    result["files"] = Value::Array(details);
    result["views"] = Value::Array(plan.views);
    result["exports"] = json!(plan.exports);
    result["checks"] = Value::Array(plan.checks);
    if !job.json {
        for (name, _) in files {
            println!("{}", out.join(name).display());
        }
    }
    Ok(())
}

fn execute(job: Job, build: Option<Options>) -> ExitCode {
    let json = job.json;
    let phase = match &build {
        None => "check",
        Some(o) if o.plan => "plan",
        Some(o) if o.view.is_some() => "view",
        _ => "build",
    };
    let mut report = json!({"schema":"printarium.result/3","phase":phase,"ok":true,"published":false,"root":null,
        "entries":[],"files":[],"views":[],"exports":[],"checks":[],"changes":{"added":[],"modified":[],"removed":[]},"diagnostics":[]});
    let mut active = String::new();
    let status = match run(job, build, &mut report, &mut active) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !json {
                eprintln!("{e}")
            }
            let pos = |p: Position| json!({"line":p.line,"column":p.column});
            let located = !e.path.as_os_str().is_empty();
            report["ok"] = json!(false);
            report["diagnostics"] = json!([{"code":if located{"source"}else{"build"},"entry":active,"message":e.message,
               "path":located.then(||e.path.to_string_lossy().replace('\\',"/")),"start":located.then(||pos(e.start)),"end":located.then(||pos(e.end))}]);
            ExitCode::FAILURE
        }
    };
    if json {
        println!("{report}")
    }
    status
}
pub fn run_cli() -> ExitCode {
    #[cfg(feature = "typeset")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--internal-typeset")) {
        return finish(crate::typeset_job::worker());
    }
    match Cli::parse().command {
        Command::Check(job) => execute(job, None),
        Command::Build { job, options } => execute(job, Some(options)),
        Command::Lsp => finish(crate::lsp::run()),
    }
}
fn finish(result: Result<(), String>) -> ExitCode {
    if let Err(e) = result {
        eprintln!("{e}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
