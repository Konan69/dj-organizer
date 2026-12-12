use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use actions::{Action, Dispatcher};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, JsonObject, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde_json::{Value, json};

const LIBRARY: &str = "headroom://library";
const SETS: &str = "headroom://sets";
const ACTIVE_SET: &str = "headroom://set/active";
const LIVE: &str = "headroom://live";
const ATTEMPTS: &str = "headroom://attempts";
const LEARN: &str = "headroom://learn";

static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    let schema = schemars::schema_for!(Action).to_value();
    schema["oneOf"]
        .as_array()
        .expect("Action schema has one variant per tool")
        .iter()
        .map(|variant| {
            let name = variant["properties"]["action"]["const"]
                .as_str()
                .expect("Action schema has a constant discriminator");
            let mut input = variant.as_object().expect("Action variant schema").clone();
            let description = input
                .remove("description")
                .and_then(|value| value.as_str().map(str::to_owned));
            if let Some(properties) = input.get_mut("properties").and_then(Value::as_object_mut) {
                properties.remove("action");
            }
            if let Some(required) = input.get_mut("required").and_then(Value::as_array_mut) {
                required.retain(|field| field != "action");
            }
            if let Some(definitions) = schema.get("$defs") {
                input.insert("$defs".into(), definitions.clone());
            }
            Tool::new_with_raw(name.to_owned(), description.map(Cow::Owned), input)
        })
        .collect()
});

pub(crate) struct Headroom {
    pub(crate) dispatcher: Arc<Dispatcher>,
}

impl Headroom {
    pub(crate) fn tools(&self) -> ListToolsResult {
        ListToolsResult::with_all_items(TOOLS.clone())
    }

    pub(crate) fn run_tool(
        &self,
        request: CallToolRequestParams,
    ) -> Result<CallToolResult, ErrorData> {
        if !TOOLS.iter().any(|tool| tool.name == request.name) {
            return Err(ErrorData::invalid_params("Unknown tool", None));
        }
        let mut arguments: JsonObject = request.arguments.unwrap_or_default();
        if arguments
            .insert("action".into(), json!(request.name))
            .is_some()
        {
            return Err(ErrorData::invalid_params(
                "Unexpected action argument",
                None,
            ));
        }
        let action = serde_json::from_value::<Action>(Value::Object(arguments))
            .map_err(|error| ErrorData::invalid_params(error.to_string(), None))?;
        Ok(match self.dispatcher.dispatch(action) {
            Ok(outcome) => {
                let mut result = CallToolResult::structured(json!(outcome));
                use base64::{Engine, engine::general_purpose::STANDARD};
                for image in outcome.visual_frames {
                    result.content.push(ContentBlock::image(STANDARD.encode(image), "image/png"));
                }
                if let Some(frames) = outcome.video_frames {
                    result.content.push(ContentBlock::image(STANDARD.encode(frames), "image/jpeg"));
                }
                result
            }
            Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
        })
    }

    pub(crate) fn resources(&self) -> ListResourcesResult {
        ListResourcesResult::with_all_items(
            [
                (LIBRARY, "Library summary"),
                (SETS, "Saved sets"),
                (ACTIVE_SET, "Active set"),
                (LIVE, "Live decks & controller"),
                (ATTEMPTS, "Recent practice takes"),
                (LEARN, "Saved mixes and decompositions"),
            ]
            .into_iter()
            .map(|(uri, name)| Resource::new(uri, name).with_mime_type("application/json"))
            .collect(),
        )
    }

    pub(crate) fn resource(&self, uri: String) -> Result<ReadResourceResult, ErrorData> {
        let read = |action| {
            self.dispatcher
                .dispatch(action)
                .map(|outcome| outcome.data)
                .map_err(|error| ErrorData::internal_error(error.to_string(), None))
        };
        let value = match uri.as_str() {
            LIBRARY => read(Action::LibrarySummary)?,
            SETS => read(Action::ListSets)?,
            ACTIVE_SET => {
                let draft = read(Action::GetSet { set_id: None })?;
                let set_id = draft["set_id"].as_str().map(str::to_owned);
                let gaps = read(Action::SetGaps { set_id })?;
                json!({ "draft": draft, "gaps": gaps })
            }
            LIVE => read(Action::LiveStatus)?,
            ATTEMPTS => read(Action::ListAttempts { limit: Some(20) })?,
            LEARN => {
                let videos = read(Action::ListLearnVideos)?;
                let decompositions = self
                    .dispatcher
                    .backend()
                    .list_mix_decompositions()
                    .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
                json!({ "videos": videos, "decompositions": decompositions })
            }
            _ => {
                return Err(ErrorData::resource_not_found(
                    "Unknown Headroom resource",
                    None,
                ));
            }
        };
        Ok(ReadResourceResult::new(vec![
            ResourceContents::text(value.to_string(), uri).with_mime_type("application/json"),
        ]))
    }

    pub(crate) fn initialize_http(&self, version: ProtocolVersion) -> ServerConfig {
        let config = self.get_info();
        if self.supported_protocol_versions().contains(&version) {
            config.with_protocol_version(version)
        } else {
            config
        }
    }
}

impl ServerHandler for Headroom {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new(
            crate::SERVER_NAME,
            env!("CARGO_PKG_VERSION"),
        ))
        .with_protocol_version(ProtocolVersion::V_2025_11_25)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(ProtocolVersion::known_up_to(&ProtocolVersion::V_2025_11_25))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(self.tools())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let server = Headroom { dispatcher: Arc::clone(&self.dispatcher) };
        tokio::task::spawn_blocking(move || server.run_tool(request))
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
            .map(Into::into)
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(self.resources())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        self.resource(request.uri).map(Into::into)
    }
}
