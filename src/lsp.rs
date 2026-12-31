//! A synchronous stdio endpoint. Only transport and editor state live here.
//! The compiler owns all PF parsing, module resolution and diagnostics.

mod calls;
mod features;
mod fixes;
mod format;
mod help;
mod imports;
mod marks;
mod outline;
mod paths;
mod printing;
mod rename;
mod selectors;
mod semantic;
mod workspace;

use crate::diagnostic::io_message;
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};
use workspace::Workspace;

pub fn run() -> Result<(), String> {
    let input = io::stdin();
    let output = io::stdout();
    serve(input.lock(), output.lock()).map_err(io_message)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// Limit both the header and allocation before accepting an untrusted frame.
fn frame(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut headers = reader.take(8192);
    let mut length = None;
    let mut line = String::new();
    loop {
        line.clear();
        if headers.read_line(&mut line)? == 0 {
            if headers.limit() == 8192 {
                return Ok(None);
            }
            return Err(invalid("LSP header too long or incomplete"));
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| invalid("invalid LSP header"))?;
        if key.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err(invalid("duplicate Content-Length"));
            }
            let size = value
                .trim()
                .parse::<usize>()
                .map_err(|_| invalid("invalid Content-Length"))?;
            if size > 32 * 1024 * 1024 {
                return Err(invalid("LSP message too large"));
            }
            length = Some(size);
        }
    }
    let mut body = vec![0; length.ok_or_else(|| invalid("missing Content-Length"))?];
    reader.read_exact(&mut body)?;
    Ok(Some(body))
}

fn send(out: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(out, "Content-Length: {}\r\n\r\n", body.len())?;
    out.write_all(&body)?;
    out.flush()
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn capabilities() -> Value {
    json!({
        "capabilities": {
            "positionEncoding":"utf-16",
            "textDocumentSync":{"openClose":true,"change":2,"save":true},
            "hoverProvider":true,
            "definitionProvider":true,
            "referencesProvider":true,
            "documentSymbolProvider":true,
            "workspaceSymbolProvider":true,
            "colorProvider":true,
            "inlayHintProvider":true,
            "renameProvider":{"prepareProvider":true},
            "documentFormattingProvider":true,
            "documentRangeFormattingProvider":true,
            "codeActionProvider":{"codeActionKinds":["quickfix","source.organizeImports"]},
            "completionProvider":{"triggerCharacters":["."," ",",","/",":","\""]},
            "signatureHelpProvider":{"triggerCharacters":["(",","],"retriggerCharacters":["="]},
            "semanticTokensProvider":{"legend":semantic::legend(),"full":true}
        },
        "serverInfo":{"name":"Printarium","version":env!("CARGO_PKG_VERSION")}
    })
}

fn serve(mut reader: impl BufRead, mut out: impl Write) -> io::Result<()> {
    let mut workspace = None::<Workspace>;
    let mut shutdown = false;
    while let Some(bytes) = frame(&mut reader)? {
        let Ok(msg) = serde_json::from_slice::<Value>(&bytes) else {
            send(&mut out, &error(&Value::Null, -32700, "invalid JSON"))?;
            continue;
        };
        let Some(method) = msg["method"].as_str().filter(|_| msg["jsonrpc"] == "2.0") else {
            send(&mut out, &error(&Value::Null, -32600, "invalid request"))?;
            continue;
        };
        let params = &msg["params"];
        let Some(id) = msg.get("id") else {
            if method == "exit" {
                return if shutdown {
                    Ok(())
                } else {
                    Err(invalid("received exit before shutdown"))
                };
            }
            if !shutdown
                && let Some(ws) = &mut workspace
                && ws.update(method, params).is_some()
            {
                ws.publish(&mut out)?;
            }
            continue;
        };
        let response = if shutdown {
            error(id, -32600, "language server has shut down")
        } else if method == "initialize" && workspace.is_none() {
            workspace = Some(Workspace::new(params));
            json!({"jsonrpc":"2.0","id":id,"result":capabilities()})
        } else if let Some(ws) = &workspace {
            match method {
                "initialize" => error(id, -32600, "language server already initialized"),
                "shutdown" => {
                    shutdown = true;
                    json!({"jsonrpc":"2.0","id":id,"result":null})
                }
                "textDocument/hover"
                | "textDocument/documentSymbol"
                | "textDocument/documentColor"
                | "textDocument/colorPresentation"
                | "textDocument/inlayHint"
                | "workspace/symbol"
                | "textDocument/rename"
                | "textDocument/prepareRename"
                | "textDocument/formatting"
                | "textDocument/rangeFormatting"
                | "textDocument/codeAction"
                | "textDocument/definition"
                | "textDocument/completion"
                | "textDocument/signatureHelp"
                | "textDocument/semanticTokens/full"
                | "textDocument/references" => match ws.query(method, params) {
                    Some(result) if result["error"].is_string() => {
                        error(id, -32803, result["error"].as_str().unwrap())
                    }
                    Some(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                    None => error(id, -32602, "invalid document or position"),
                },
                _ => error(id, -32601, "method not found"),
            }
        } else {
            error(id, -32002, "language server not initialized")
        };
        send(&mut out, &response)?;
    }
    if shutdown {
        Ok(())
    } else {
        Err(invalid("unexpected end of LSP input"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_bad_length_before_allocating_or_dispatching() {
        for input in [
            "Content-Type: text/plain\r\n\r\n",
            "Content-Length: 999999999\r\n\r\n",
            "Content-Length: 1\r\nContent-Length: 2\r\n\r\nX",
            "Content-Length: 5\r\n\r\n{}",
        ] {
            assert!(frame(&mut input.as_bytes()).is_err());
        }
    }
}
