//! Forme d'une réponse : les services n'appliquent pas tous les mêmes règles de schéma.

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::agent::{AgentErrorCode, coded_error};

/// Le schéma sans ses bornes de liste, qu'Anthropic refuse. Elles deviennent une consigne.
pub(super) fn without_list_limits(shape: &Value) -> Value {
    match shape {
        Value::Object(fields) => {
            let mut kept = fields
                .iter()
                .filter(|(name, _)| !matches!(name.as_str(), "minItems" | "maxItems"))
                .map(|(name, value)| (name.clone(), without_list_limits(value)))
                .collect::<Map<_, _>>();
            if let Some(most) = fields.get("maxItems").and_then(Value::as_u64) {
                let least = fields.get("minItems").and_then(Value::as_u64);
                let limit = if least == Some(most) {
                    format!("Exactement {most} éléments.")
                } else {
                    format!("{most} éléments au plus.")
                };
                kept.insert("description".to_string(), json!(limit));
            }
            Value::Object(kept)
        }
        Value::Array(values) => values.iter().map(without_list_limits).collect(),
        other => other.clone(),
    }
}

/// La réponse, si elle a la forme demandée. Une liste trop longue perd sa fin. Un texte qui
/// n'est pas du JSON est rendu tel quel : il peut avoir été coupé.
pub(super) fn checked(answer: String, shape: &Value) -> Result<String> {
    let Ok(mut value) = serde_json::from_str::<Value>(&answer) else {
        return Ok(answer);
    };
    let before = value.clone();
    if let Err(place) = fit(&mut value, shape) {
        return Err(coded_error(
            AgentErrorCode::AiAnswerInvalid,
            format!("the model did not follow the requested format at `{place}`"),
        ));
    }
    Ok(if value == before {
        answer
    } else {
        value.to_string()
    })
}

/// Rend l'endroit fautif.
fn fit(value: &mut Value, shape: &Value) -> Result<(), String> {
    let allowed = shape.get("enum").and_then(Value::as_array);
    if allowed.is_some_and(|allowed| !allowed.contains(value)) {
        return Err("enum".to_string());
    }
    match (shape.get("type").and_then(Value::as_str), value) {
        (Some("object"), Value::Object(fields)) => {
            let properties = shape.get("properties").and_then(Value::as_object);
            for (name, property) in properties.into_iter().flatten() {
                let field = fields.get_mut(name).ok_or_else(|| name.clone())?;
                fit(field, property).map_err(|place| format!("{name}.{place}"))?;
            }
            Ok(())
        }
        (Some("array"), Value::Array(items)) => {
            let limit = |name: &str| {
                shape
                    .get(name)
                    .and_then(Value::as_u64)
                    .and_then(|limit| usize::try_from(limit).ok())
            };
            let (least, most) = (limit("minItems"), limit("maxItems"));
            if least.is_some_and(|least| items.len() < least) {
                return Err("minItems".to_string());
            }
            if let Some(most) = most.filter(|most| items.len() > *most) {
                // Un nombre exact relie chaque élément à une image : en couper un décalerait tout.
                if least == Some(most) {
                    return Err("maxItems".to_string());
                }
                items.truncate(most);
            }
            let Some(item_shape) = shape.get("items") else {
                return Ok(());
            };
            items
                .iter_mut()
                .try_for_each(|item| fit(item, item_shape))
                .map_err(|place| format!("items.{place}"))
        }
        (Some("string"), Value::String(_)) => Ok(()),
        (Some("integer"), Value::Number(number)) if number.is_i64() || number.is_u64() => Ok(()),
        (kind, _) => Err(format!("type {}", kind.unwrap_or("inconnu"))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::fit;

    fn fitted(count: usize, shape: &Value) -> Result<usize, String> {
        let mut value = json!(vec!["a"; count]);
        fit(&mut value, shape)?;
        Ok(value.as_array().map_or(0, Vec::len))
    }

    #[test]
    fn a_list_keeps_its_limits() {
        let at_most = json!({"type": "array", "items": {"type": "string"}, "maxItems": 2});
        assert_eq!(fitted(2, &at_most), Ok(2));
        assert_eq!(fitted(3, &at_most), Ok(2));
        let exactly = json!({"type": "array", "minItems": 2, "maxItems": 2});
        assert_eq!(fitted(1, &exactly), Err("minItems".to_string()));
        assert_eq!(fitted(2, &exactly), Ok(2));
        assert_eq!(fitted(3, &exactly), Err("maxItems".to_string()));
    }
}
