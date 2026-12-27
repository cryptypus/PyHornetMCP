use serde::{Deserialize, Serialize};

pub const PLUGIN_API_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapability {
    WorkflowNodes,
    EventTriggers,
    DebugVisualization,
    ProjectAnalyzer,
    RuntimeIntegration,
    ReportGenerator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub api_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub entry_point: String,
    pub capabilities: Vec<PluginCapability>,
    pub approved: bool,
    pub enabled: bool,
}
