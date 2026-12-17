use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RelayFieldChoice {
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub label: String,
}

/// A field of a connector kind, as `GET /api/x/pocket-relay/connectors` lists it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayConnectorField {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub label: String,
    /// `text`, `secret`, `number`, `boolean`, `choice`, or `textarea`.
    #[serde(default, rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub multiline: bool,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub choices: Vec<RelayFieldChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RelayFileCaps {
    #[serde(default)]
    pub max: u32,
    #[serde(default)]
    pub max_bytes: u64,
}

/// A kind of connector that is loaded on the server.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayConnectorKind {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `poll` or `stream`.
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub mentions: bool,
    /// `true`, `false`, or the name of the field that turns the limit per author on.
    #[serde(default)]
    pub author_limit: Value,
    #[serde(default)]
    pub reply: bool,
    #[serde(default)]
    pub files: Option<RelayFileCaps>,
    #[serde(default)]
    pub fetch: bool,
    #[serde(default)]
    pub fields: Vec<RelayConnectorField>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayConnectorStatus {
    /// `off`, `starting`, `running`, `waiting`, `failed`, `stopped`, or `no-connector`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_error_at: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub last_event_at: Option<u64>,
    #[serde(default)]
    pub delivered: u64,
    #[serde(default)]
    pub dropped: u64,
    #[serde(default)]
    pub pending: u64,
}

/// A connector as the server shows it: no secret values, only whether each secret is set.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayConnectorView {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub target: ConversationId,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub owner_ids: Vec<String>,
    #[serde(default)]
    pub mention_only: bool,
    #[serde(default)]
    pub per_hour: u32,
    #[serde(default)]
    pub per_author: u32,
    #[serde(default)]
    pub values: HashMap<String, Value>,
    #[serde(default)]
    pub secrets: HashMap<String, bool>,
    #[serde(default)]
    pub status: RelayConnectorStatus,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub created_at: u64,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelaySessionRef {
    #[serde(default)]
    pub id: ConversationId,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub archived: bool,
}

/// `GET /api/x/pocket-relay/connectors`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayConnectorsResponse {
    #[serde(default)]
    pub kinds: Vec<RelayConnectorKind>,
    #[serde(default)]
    pub connectors: Vec<RelayConnectorView>,
    #[serde(default)]
    pub sessions: Vec<RelaySessionRef>,
}

/// A change to one secret field. A secret that is not named keeps its value on the server.
#[derive(Clone, PartialEq, Eq)]
pub enum RelaySecretChange {
    /// Sent as `null`: the server clears the secret.
    Clear,
    /// Sent as text: the server replaces the secret.
    Set(String),
}

impl std::fmt::Debug for RelaySecretChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Clear => f.write_str("Clear"),
            Self::Set(_) => f.write_str("Set(<redacted>)"),
        }
    }
}

/// The body of `POST connectors` and `PUT connectors/:id`. Secrets are write-only: `Debug` never prints them.
#[derive(Clone, Default)]
pub struct RelayConnectorInput {
    pub name: String,
    /// Ignored by `PUT`: a connector keeps its kind.
    pub kind: String,
    pub enabled: bool,
    pub target: ConversationId,
    pub instructions: String,
    pub owner_ids: Vec<String>,
    pub mention_only: bool,
    pub per_hour: u32,
    pub per_author: u32,
    /// Values of the fields that are not secret.
    pub values: HashMap<String, Value>,
    /// Changes to secret fields, by field name. A secret that is absent here keeps its value.
    pub secrets: HashMap<String, RelaySecretChange>,
}

impl RelayConnectorInput {
    /// An enabled connector with the web form's default limits (30 per hour, 10 per author).
    pub fn new(name: impl Into<String>, kind: impl Into<String>, target: ConversationId) -> Self {
        Self {
            name: name.into(),
            kind: kind.into(),
            enabled: true,
            target,
            per_hour: 30,
            per_author: 10,
            ..Self::default()
        }
    }
}

impl std::fmt::Debug for RelayConnectorInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut secret_names: Vec<&String> = self.secrets.keys().collect();
        secret_names.sort();
        f.debug_struct("RelayConnectorInput")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("enabled", &self.enabled)
            .field("target", &self.target)
            .field("instructions", &self.instructions)
            .field("owner_ids", &self.owner_ids)
            .field("mention_only", &self.mention_only)
            .field("per_hour", &self.per_hour)
            .field("per_author", &self.per_author)
            .field("values", &self.values)
            .field("secrets", &secret_names)
            .finish()
    }
}

impl Serialize for RelayConnectorInput {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;

        let mut values: serde_json::Map<String, Value> = self
            .values
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (name, change) in &self.secrets {
            let value = match change {
                RelaySecretChange::Clear => Value::Null,
                RelaySecretChange::Set(text) => Value::String(text.clone()),
            };
            values.insert(name.clone(), value);
        }

        let mut s = serializer.serialize_struct("RelayConnectorInput", 10)?;
        s.serialize_field("name", &self.name)?;
        s.serialize_field("kind", &self.kind)?;
        s.serialize_field("enabled", &self.enabled)?;
        s.serialize_field("target", &self.target)?;
        s.serialize_field("instructions", &self.instructions)?;
        s.serialize_field("ownerIds", &self.owner_ids)?;
        s.serialize_field("mentionOnly", &self.mention_only)?;
        s.serialize_field("perHour", &self.per_hour)?;
        s.serialize_field("perAuthor", &self.per_author)?;
        s.serialize_field("values", &values)?;
        s.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_input_debug_hides_secret_values() {
        let mut input = RelayConnectorInput::new("Discord", "discord", 4);
        input.secrets.insert(
            "token".into(),
            RelaySecretChange::Set("hunter2-very-secret".into()),
        );
        let printed = format!("{input:?}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(printed.contains("token"));
        let change = format!("{:?}", RelaySecretChange::Set("hunter2".into()));
        assert!(!change.contains("hunter2"));
    }
}
