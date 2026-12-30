//! Local provider settings. A key belongs to one immutable destination and one random ID.
//! There is no export, change line, agent tool or fallback file for these settings.
mod http;
#[cfg(test)]
pub(crate) mod tests;
use crate::{CoreError, ProjectStore, db, usage::Used};
use http::Client;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

pub struct Messages<'a> {
    pub system: &'a str,
    pub user: &'a str,
}
pub trait Provider {
    fn stream(&self, m: Messages<'_>, stop: &AtomicBool, part: &mut dyn FnMut(&str)) -> Result<(), CoreError>;
    /// What the last answer counted. Nothing when none came.
    fn used(&self) -> Option<Used> {
        None
    }
    fn send(&self, m: Messages<'_>, stop: &AtomicBool) -> Result<String, CoreError> {
        let mut text = String::new();
        self.stream(m, stop, &mut |s| text.push_str(s))?;
        Ok(text)
    }
    fn json(&self, m: Messages<'_>, stop: &AtomicBool) -> Result<Value, CoreError> {
        serde_json::from_str(unfenced(&self.send(m, stop)?))
            .map_err(|_| CoreError::invalid("The provider didn't return JSON."))
    }
}
/// Many models put JSON in a Markdown code block, even when told not to.
fn unfenced(text: &str) -> &str {
    let text = text.trim();
    let inner = text.strip_prefix("```").and_then(|rest| rest.strip_suffix("```"));
    inner.and_then(|rest| rest.split_once('\n')).map_or(text, |(_, body)| body)
}
pub(crate) fn create_table(c: &Connection) -> Result<(), CoreError> {
    c.execute_batch("CREATE TABLE ai_provider(id TEXT PRIMARY KEY, name TEXT NOT NULL, model TEXT NOT NULL, keyed INTEGER NOT NULL, active INTEGER NOT NULL);")?;
    Ok(())
}
#[derive(uniffi::Record, Serialize, Clone)]
pub struct AiProvider {
    pub id: String,
    pub name: String,
    pub model: String,
    pub keyed: bool,
    pub active: bool,
}

fn locked(_: keyring::Error) -> CoreError {
    CoreError::invalid("Couldn't use the system password store. Unlock it and try again.")
}
impl AiProvider {
    fn entry(&self) -> Result<keyring::Entry, CoreError> {
        keyring::Entry::new("Mugen AI providers", &format!("{} {}", self.id, self.name)).map_err(locked)
    }
    pub fn client(&self) -> Result<impl Provider, CoreError> {
        let key = if self.keyed { self.entry()?.get_password().map_err(locked)? } else { String::new() };
        Client::new(&self.name, key, self.model.clone())
    }
    fn forget(&self) -> Result<(), CoreError> {
        if self.keyed {
            match self.entry()?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => (),
                Err(e) => return Err(locked(e)),
            }
        }
        Ok(())
    }
}
#[uniffi::export]
impl ProjectStore {
    pub fn ai_providers(&self) -> Result<Vec<AiProvider>, CoreError> {
        let c = self.connection();
        let mut q = c.prepare("SELECT id,name,model,keyed,active FROM ai_provider ORDER BY active DESC,name,model")?;
        let rows = q.query_map([], |r| {
            Ok(AiProvider { id: r.get(0)?, name: r.get(1)?, model: r.get(2)?, keyed: r.get(3)?, active: r.get(4)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn ai_test(&self, name: String, key: String) -> Result<Vec<String>, CoreError> {
        self.ai_models(name, key, &AtomicBool::default())
    }
    pub fn ai_add(&self, name: String, key: String, model: String) -> Result<AiProvider, CoreError> {
        self.ai_save(name, key, model, &AtomicBool::default())
    }
    pub fn ai_select(&self, id: String, remove: bool) -> Result<(), CoreError> {
        let row = self
            .ai_providers()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::invalid("Choose a saved provider."))?;
        if remove {
            row.forget()?;
            self.connection().execute("DELETE FROM ai_provider WHERE id=?1", [id])?;
        } else {
            self.connection().execute(
                "UPDATE ai_provider SET active=(id=?1) WHERE EXISTS(SELECT 1 FROM ai_provider WHERE id=?1)",
                [id],
            )?;
        }
        Ok(())
    }
}

impl ProjectStore {
    pub(crate) fn ai_models(&self, name: String, key: String, stop: &AtomicBool) -> Result<Vec<String>, CoreError> {
        Client::new(&name, key, String::new())?.models(stop)
    }
    pub(crate) fn ai_save(
        &self,
        name: String,
        key: String,
        model: String,
        stop: &AtomicBool,
    ) -> Result<AiProvider, CoreError> {
        let client = Client::new(&name, key, model.clone())?;
        if !client.models(stop)?.contains(&model) {
            return Err(CoreError::invalid("Test again and choose a model from the list."));
        }
        let row = AiProvider { id: db::new_id(), name, model, keyed: !client.key.is_empty(), active: true };
        if row.keyed {
            row.entry()?.set_password(&client.key).map_err(locked)?;
        }
        if let Err(error) = self.insert_provider(&row) {
            row.forget()?;
            return Err(error);
        }
        Ok(row)
    }
    fn insert_provider(&self, row: &AiProvider) -> Result<(), CoreError> {
        let mut c = self.connection();
        let tx = c.transaction()?;
        tx.execute("UPDATE ai_provider SET active=0", [])?;
        tx.execute("INSERT INTO ai_provider VALUES(?1,?2,?3,?4,1)", params![row.id, row.name, row.model, row.keyed])?;
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn command(store: &ProjectStore, words: &[String]) -> Result<Value, CoreError> {
    use std::io::{self, BufRead, Read};
    let key = || {
        let mut s = String::new();
        io::stdin()
            .lock()
            .take(1202)
            .read_line(&mut s)
            .map_err(|_| CoreError::invalid("Couldn't read a key from stdin."))?;
        Ok::<_, CoreError>(s.trim_end_matches(['\r', '\n']).to_owned())
    };
    let args = words.iter().map(String::as_str).collect::<Vec<_>>();
    Ok(match args.as_slice() {
        ["list"] => serde_json::json!(store.ai_providers()?),
        ["test", name] => serde_json::json!(store.ai_test((*name).into(), key()?)?),
        ["add", name, model] => serde_json::json!(store.ai_add((*name).into(), key()?, (*model).into())?),
        [op @ ("use" | "remove"), id] => {
            store.ai_select((*id).into(), *op == "remove")?;
            Value::Bool(true)
        }
        _ => {
            return Err(CoreError::invalid(
                "Use provider list, test NAME, add NAME MODEL, use ID or remove ID. Pipe a key or a blank line into test and add.",
            ));
        }
    })
}
