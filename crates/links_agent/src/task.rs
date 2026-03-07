use crate::schema::ToolDefinition;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct TaskInput {
    pub selected_text: String,
    pub line_start: usize,
    pub col_start: usize,
    pub line_end: usize,
    pub col_end: usize,
    pub links_root: PathBuf,
}

pub trait TaskDefinition: Send + Sync {
    fn task_type(&self) -> &str;
    fn model(&self) -> &str;
    fn provider_route(&self) -> Option<&str> {
        None
    }
    fn system_prompt(&self) -> String;
    fn instruction(&self, input: &TaskInput) -> String;
    fn validate_output(&self, output: &Value) -> Result<(), String>;
    fn tool_definitions(&self) -> Vec<ToolDefinition> {
        Vec::new()
    }
    fn tool_choice(&self, _provider_route: Option<&str>) -> Option<Value> {
        None
    }
    fn result_tool_name(&self) -> Option<&str> {
        None
    }
    fn execute_function_tool(
        &self,
        _name: &str,
        _arguments: &Value,
        _input: &TaskInput,
    ) -> Result<Option<Value>, String> {
        Ok(None)
    }
}
