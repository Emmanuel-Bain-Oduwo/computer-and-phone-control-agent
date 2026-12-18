//! API keys in the desktop's keyring (the Secret Service: KDE Wallet, GNOME
//! Keyring), as the Mac app keeps them in the login Keychain. A key is stored
//! under `application=freefall, env=<VARIABLE>` and handed only to the brain
//! the app starts, as that process's environment; it is never written to a
//! file or a log.

use std::collections::HashMap;

use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const SS: &str = "org.freedesktop.secrets";
const SS_PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const ITEM: &str = "org.freedesktop.Secret.Item";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";

fn e(err: impl std::fmt::Display) -> String {
    format!("keyring: {err}")
}

/// (session, parameters, value, content type), the Secret Service's secret struct.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

pub struct Keyring {
    conn: Connection,
    session: OwnedObjectPath,
}

impl Keyring {
    pub fn connect() -> Result<Keyring, String> {
        let conn = Connection::session().map_err(e)?;
        // "plain": the secret crosses only the user's own session bus.
        let reply = conn
            .call_method(
                Some(SS),
                SS_PATH,
                Some(SERVICE),
                "OpenSession",
                &("plain", Value::from("")),
            )
            .map_err(e)?;
        let (_out, session): (OwnedValue, OwnedObjectPath) = reply.body().deserialize().map_err(e)?;
        Ok(Keyring { conn, session })
    }

    fn attrs(env: &str) -> HashMap<&str, &str> {
        HashMap::from([("application", "freefall"), ("env", env)])
    }

    fn unlock(&self, paths: &[OwnedObjectPath]) -> Result<(), String> {
        let reply = self
            .conn
            .call_method(Some(SS), SS_PATH, Some(SERVICE), "Unlock", &(paths,))
            .map_err(e)?;
        let (_unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = reply.body().deserialize().map_err(e)?;
        self.prompt(prompt)
    }

    /// Show the keyring's own unlock prompt, if it asked for one, and wait.
    fn prompt(&self, prompt: OwnedObjectPath) -> Result<(), String> {
        if prompt.as_str() == "/" {
            return Ok(());
        }
        let proxy = zbus::blocking::Proxy::new(&self.conn, SS, prompt.clone(), PROMPT).map_err(e)?;
        let mut done = proxy.receive_signal("Completed").map_err(e)?;
        proxy.call_method("Prompt", &("",)).map_err(e)?;
        let msg = done.next().ok_or("keyring prompt closed")?;
        let (dismissed, _): (bool, OwnedValue) = msg.body().deserialize().map_err(e)?;
        if dismissed {
            Err("keyring stayed locked".into())
        } else {
            Ok(())
        }
    }

    /// The key kept for `env` (for example OPENAI_COMPATIBLE_API_KEY).
    pub fn get(&self, env: &str) -> Result<Option<String>, String> {
        let reply = self
            .conn
            .call_method(Some(SS), SS_PATH, Some(SERVICE), "SearchItems", &(Self::attrs(env),))
            .map_err(e)?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = reply.body().deserialize().map_err(e)?;
        let item = match (unlocked.first(), locked.first()) {
            (Some(i), _) => i.clone(),
            (None, Some(i)) => {
                self.unlock(std::slice::from_ref(i))?;
                i.clone()
            }
            (None, None) => return Ok(None),
        };
        let reply = self
            .conn
            .call_method(Some(SS), item.as_str(), Some(ITEM), "GetSecret", &(&self.session,))
            .map_err(e)?;
        let (secret,): (Secret,) = reply.body().deserialize().map_err(e)?;
        String::from_utf8(secret.2)
            .map(Some)
            .map_err(|_| "keyring: the key is not text".into())
    }

    /// Keep `key` for `env` in the default collection, replacing an old one.
    pub fn set(&self, env: &str, key: &str) -> Result<(), String> {
        let reply = self
            .conn
            .call_method(Some(SS), SS_PATH, Some(SERVICE), "ReadAlias", &("default",))
            .map_err(e)?;
        let (collection,): (OwnedObjectPath,) = reply.body().deserialize().map_err(e)?;
        if collection.as_str() == "/" {
            return Err("keyring: no default collection (open your wallet or keyring once)".into());
        }
        self.unlock(std::slice::from_ref(&collection))?;
        let mut props: HashMap<&str, Value> = HashMap::new();
        props.insert(
            "org.freedesktop.Secret.Item.Label",
            Value::from(format!("Freefall {env}")),
        );
        props.insert("org.freedesktop.Secret.Item.Attributes", Value::from(Self::attrs(env)));
        let secret: (ObjectPath, Vec<u8>, Vec<u8>, &str) = (
            ObjectPath::from(&self.session),
            Vec::new(),
            key.as_bytes().to_vec(),
            "text/plain",
        );
        let reply = self
            .conn
            .call_method(
                Some(SS),
                collection.as_str(),
                Some(COLLECTION),
                "CreateItem",
                &(props, secret, true),
            )
            .map_err(e)?;
        let (_item, prompt): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize().map_err(e)?;
        self.prompt(prompt)
    }

    pub fn delete(&self, env: &str) -> Result<(), String> {
        let reply = self
            .conn
            .call_method(Some(SS), SS_PATH, Some(SERVICE), "SearchItems", &(Self::attrs(env),))
            .map_err(e)?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = reply.body().deserialize().map_err(e)?;
        for item in unlocked.iter().chain(locked.iter()) {
            let reply = self
                .conn
                .call_method(Some(SS), item.as_str(), Some(ITEM), "Delete", &())
                .map_err(e)?;
            let (prompt,): (OwnedObjectPath,) = reply.body().deserialize().map_err(e)?;
            self.prompt(prompt)?;
        }
        Ok(())
    }
}
