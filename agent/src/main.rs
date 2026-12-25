//! cutting-room-agent: edit Cutting Room projects without the window.
//!
//!   cutting-room-agent mcp                                   an MCP server on stdin/stdout
//!   cutting-room-agent tools                                 lists the commands
//!   cutting-room-agent <command> --project "My Video" ...    runs one command, prints JSON
//!
//! Both faces run the same table of tools (tools.rs).

mod edit;
mod mcp;
mod media;
mod render;
mod tools;

use serde_json::{json, Map, Value};
use std::process::ExitCode;
use tools::{Ctx, Tool};

fn main() -> ExitCode {
    die_together();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ctx = Ctx::new();
    match args.first().map(String::as_str) {
        Some("mcp") => {
            mcp::serve(std::sync::Arc::new(ctx));
            ExitCode::SUCCESS
        }
        None | Some("help" | "--help" | "-h" | "tools") => {
            help(args.get(1).map(String::as_str));
            ExitCode::SUCCESS
        }
        Some("--version") => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(name) => match command(&ctx, name, &args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
    }
}

fn find(name: &str) -> Option<Tool> {
    let name = name.replace('-', "_");
    tools::all().into_iter().find(|t| t.name == name)
}

fn help(one: Option<&str>) {
    if let Some(t) = one.and_then(find) {
        println!("{}\n\n{}\n", t.name, t.about);
        for (k, v) in t.schema["properties"].as_object().into_iter().flatten() {
            let must = t.schema["required"].as_array().is_some_and(|r| r.iter().any(|x| x == k));
            println!("  --{:<14} {}{}", k.replace('_', "-"), if must { "(needed) " } else { "" }, v["description"].as_str().unwrap_or(""));
        }
        return;
    }
    println!(
        "Cutting Room for agents {}\n\n  cutting-room-agent mcp                  run as an MCP server\n  cutting-room-agent help <command>       what a command takes\n  cutting-room-agent <command> --project \"<folder or name>\" --option value ...\n",
        env!("CARGO_PKG_VERSION")
    );
    for t in tools::all() {
        println!("  {:<16} {}", t.name, t.about.split_inclusive(". ").next().unwrap_or(""));
    }
    println!("\nLists take the option more than once, or JSON. Pictures are saved in the folder given with --save.");
}

fn command(ctx: &Ctx, name: &str, rest: &[String]) -> Result<(), String> {
    let t = find(name).ok_or_else(|| format!("There is no command called {name}. Run \"cutting-room-agent tools\" to list them."))?;
    let (args, save) = parse(&t, rest)?;
    let mut r = tools::call(ctx, &t, &Value::Object(args))?;
    // On the command line a render is waited for to the end.
    while let (Some(id), Some("running")) = (r.json["render"].as_str().map(String::from), r.json["state"].as_str()) {
        eprintln!("Rendering, {}%", r.json["percent"]);
        r = tools::call(ctx, &find("render_status").unwrap(), &json!({ "render": id, "wait_seconds": 5 }))?;
    }
    if !r.images.is_empty() {
        let dir = save.map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("cutting-room-frames"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut files = vec![];
        for (label, jpg) in &r.images {
            let f = dir.join(format!("{}.jpg", cr_core::util::safe_name(label)));
            std::fs::write(&f, jpg).map_err(|e| e.to_string())?;
            files.push(f.to_string_lossy().into_owned());
        }
        r.json["files"] = json!(files);
    }
    println!("{}", serde_json::to_string_pretty(&r.json).unwrap());
    if r.json["state"] == "failed" {
        return Err("The render failed.".into());
    }
    Ok(())
}

/// `--start 2 --text "HI" --upper false`, read by the types in the tool's schema.
fn parse(t: &Tool, rest: &[String]) -> Result<(Map<String, Value>, Option<String>), String> {
    let mut out = Map::new();
    let mut save = None;
    let mut it = rest.iter().peekable();
    while let Some(a) = it.next() {
        let k = a.strip_prefix("--").ok_or_else(|| format!("Expected an option starting with --, not \"{a}\"."))?.replace('-', "_");
        if k == "save" {
            save = it.next().cloned();
            continue;
        }
        let prop = &t.schema["properties"][&k];
        let kind = prop["type"].as_str().ok_or_else(|| format!("{} has no option {a}. See \"cutting-room-agent help {}\".", t.name, t.name))?;
        if kind == "boolean" && it.peek().is_none_or(|n| n.starts_with("--")) {
            out.insert(k, json!(true));
            continue;
        }
        let v = it.next().ok_or_else(|| format!("{a} needs a value."))?;
        // Anything but text is written as JSON; what does not read as JSON is left for the checks to refuse.
        let one = |kind: &str| if kind == "string" { json!(v.replace("\\n", "\n")) } else { serde_json::from_str(v).unwrap_or_else(|_| json!(v)) };
        if kind == "array" {
            let list = out.entry(k).or_insert_with(|| json!([])).as_array_mut().unwrap();
            match serde_json::from_str::<Value>(v) {
                Ok(Value::Array(w)) => list.extend(w),
                // Paths keep their backslashes, whatever letter follows them.
                _ if prop["items"]["type"] == "string" => list.push(json!(v)),
                _ => list.push(one("")),
            }
        } else if k == "text" {
            out.insert(k, one(kind));
        } else {
            out.insert(k, if kind == "string" { json!(v) } else { one(kind) });
        }
    }
    Ok((out, save))
}

/// Any FFmpeg this program started stops with it, even if it is killed.
fn die_together() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut i: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &i as *const _ as *const _, std::mem::size_of_val(&i) as u32);
        AssignProcessToJobObject(job, GetCurrentProcess()); // the handle stays open until this program ends
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn options_are_read_by_type() {
        let go = |n: &str, a: &[&str]| parse(&find(n).unwrap(), &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let (v, _) = go("add-text", &["--project", "2024", "--text", "A\\nB", "--start", "1.5", "--box", "--upper", "false"]).unwrap();
        assert_eq!(Value::Object(v), json!({ "project": "2024", "text": "A\nB", "start": 1.5, "box": true, "upper": false }));
        let (v, _) = go("import_media", &["--project", "p", "--paths", "C:\\new\\a.mp4", "--paths", "C:\\b.mp4"]).unwrap();
        assert_eq!(v["paths"], json!(["C:\\new\\a.mp4", "C:\\b.mp4"]));
        let (v, _) = go("cut_ranges", &["--ranges", "[{\"start\":1,\"end\":2}]", "--ranges", "{\"start\":3,\"end\":4}"]).unwrap();
        assert_eq!(v["ranges"], json!([{ "start": 1, "end": 2 }, { "start": 3, "end": 4 }]));
        assert!(go("undo", &["--nope", "1"]).is_err());
    }
}
