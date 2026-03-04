use schemars::schema::Schema;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum SchemaType {
    Single(&'static str),
    Many(Vec<&'static str>),
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum AdditionalProperties {
    Bool(bool),
    Schema(Box<JsonSchema>),
}

#[derive(Clone, Debug, Serialize)]
pub struct JsonSchema {
    #[serde(rename = "type")]
    pub schema_type: SchemaType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<BTreeMap<String, JsonSchema>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<JsonSchema>>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "additionalProperties"
    )]
    pub additional_properties: Option<AdditionalProperties>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
}

impl JsonSchema {
    pub fn new(schema_type: SchemaType) -> Self {
        Self {
            schema_type,
            description: None,
            properties: None,
            items: None,
            additional_properties: None,
            required: None,
        }
    }

    pub fn string() -> Self {
        Self::new(SchemaType::Single("string"))
    }

    pub fn integer() -> Self {
        Self::new(SchemaType::Single("integer"))
    }

    pub fn number() -> Self {
        Self::new(SchemaType::Single("number"))
    }

    pub fn object() -> Self {
        Self::new(SchemaType::Single("object"))
    }

    pub fn array(items: JsonSchema) -> Self {
        let mut schema = Self::new(SchemaType::Single("array"));
        schema.items = Some(Box::new(items));
        schema
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_properties(mut self, properties: BTreeMap<String, JsonSchema>) -> Self {
        self.properties = Some(properties);
        self
    }

    pub fn with_items(mut self, items: JsonSchema) -> Self {
        self.items = Some(Box::new(items));
        self
    }

    pub fn with_additional_properties(mut self, additional: AdditionalProperties) -> Self {
        self.additional_properties = Some(additional);
        self
    }

    pub fn with_required(mut self, required: Vec<String>) -> Self {
        self.required = Some(required);
        self
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolDefinition {
    #[serde(rename = "type")]
    pub tool_type: &'static str,
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
    pub parameters: ToolParameters,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum ToolParameters {
    JsonSchema(JsonSchema),
    SchemarsSchema(Schema),
}

pub fn tool_definition_value(definition: ToolDefinition) -> Value {
    serde_json::to_value(definition).unwrap_or(Value::Null)
}

pub fn schemars_parameters<T: schemars::JsonSchema>() -> ToolParameters {
    let settings = schemars::gen::SchemaSettings::default().with(|s| {
        s.inline_subschemas = true;
    });
    let schema = settings.into_generator().into_root_schema_for::<T>().schema;
    ToolParameters::SchemarsSchema(schemars::schema::Schema::Object(schema))
}
