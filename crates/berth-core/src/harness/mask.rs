use serde_json::Value;

/// Masks secrets in an MCP configuration JSON string before it is shown in UI.
pub fn mask_json(json: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return json.to_string();
    };
    let mut masked = value;
    mask_value(&mut masked);
    serde_json::to_string_pretty(&masked).unwrap_or_else(|_| json.to_string())
}

fn mask_value(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for key in map.keys().cloned().collect::<Vec<_>>() {
                let lowered = key.to_ascii_lowercase();
                if is_secret_key(&lowered) {
                    if let Some(entry) = map.get_mut(&key) {
                        *entry = Value::String("••••".to_string());
                    }
                } else if let Some(entry) = map.get_mut(&key) {
                    mask_value(entry);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                mask_value(item);
            }
        }
        _ => {}
    }
}

fn is_secret_key(lowered: &str) -> bool {
    lowered.contains("token")
        || lowered.contains("secret")
        || lowered.contains("password")
        || lowered.contains("key")
        || lowered.contains("authorization")
        || lowered.contains("credential")
        || lowered.contains("cookie")
        || lowered == "env"
        || lowered == "environment"
        || lowered == "headers"
        || lowered.contains("headers")
}

/// JSON masking facade.
pub struct McpMask;

impl McpMask {
    pub fn mask(json: &str) -> String {
        mask_json(json)
    }
}

#[allow(non_camel_case_types)]
pub type MCPMask = McpMask;
