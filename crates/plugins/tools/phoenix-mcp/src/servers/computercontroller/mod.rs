#[cfg(target_os = "macos")]
use crate::servers::subprocess::merged_path;
#[cfg(target_os = "macos")]
use base64::Engine;
use etcetera::{choose_app_strategy, AppStrategy};
use indoc::{formatdoc, indoc};
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, ErrorCode, ErrorData, Implementation, InitializeResult,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
    },
    schemars::JsonSchema,
    service::{MaybeSendFuture, RequestContext},
    tool, tool_handler, tool_router, RoleServer, ServerHandler,
};
use serde::{Deserialize, Serialize};
use std::{fs, future::Future, path::PathBuf};

#[cfg(target_os = "macos")]
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

mod docx_tool;
mod pdf_tool;
mod xlsx_tool;

#[cfg(target_os = "macos")]
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ComputerControlParams {
    pub command: String,
    #[serde(default)]
    pub capture_screenshot: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case")]
pub enum PdfOperation {
    ExtractText,
    ExtractImages,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PdfToolParams {
    pub path: String,
    pub operation: PdfOperation,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case")]
pub enum DocxOperation {
    ExtractText,
    UpdateDoc,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone, Default)]
#[serde(rename_all = "snake_case")]
pub enum DocxUpdateMode {
    #[default]
    Append,
    Replace,
    Structured,
    AddImage,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "lowercase")]
pub enum TextAlignment {
    Left,
    Center,
    Right,
    Justified,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone, Default)]
pub struct DocxTextStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<TextAlignment>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone, Default)]
pub struct DocxUpdateParams {
    #[serde(default)]
    pub mode: DocxUpdateMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<DocxTextStyle>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DocxToolParams {
    pub path: String,
    pub operation: DocxOperation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<DocxUpdateParams>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, Clone)]
#[serde(rename_all = "snake_case")]
pub enum XlsxOperation {
    ListWorksheets,
    GetColumns,
    GetRange,
    FindText,
    UpdateCell,
    GetCell,
    Save,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct XlsxToolParams {
    pub path: String,
    pub operation: XlsxOperation,
    pub worksheet: Option<String>,
    pub range: Option<String>,
    pub search_text: Option<String>,
    #[serde(default)]
    pub case_sensitive: bool,
    pub row: Option<u64>,
    pub col: Option<u64>,
    pub value: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ComputerControllerServer {
    tool_router: ToolRouter<Self>,
    cache_dir: PathBuf,
    instructions: String,
    #[cfg(target_os = "macos")]
    peekaboo_installed: Arc<AtomicBool>,
}

impl Default for ComputerControllerServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router(router = tool_router)]
impl ComputerControllerServer {
    pub fn new() -> Self {
        let cache_dir = choose_app_strategy(crate::servers::APP_STRATEGY.clone()).map_or_else(
            |_| std::env::temp_dir(),
            |strategy| strategy.in_cache_dir("computer_controller"),
        );

        if let Err(error) = fs::create_dir_all(&cache_dir) {
            tracing::warn!(
                cache_dir = %cache_dir.display(),
                %error,
                "failed to create computer controller cache directory"
            );
        }

        #[cfg(target_os = "macos")]
        let os_specific_instructions = indoc! {r#"
            Here are some extra tools:
            computer_control — Peekaboo CLI for macOS UI automation (auto-installed via Homebrew).
              Peekaboo captures/inspects screens, targets UI elements, drives input, and manages
              apps/windows/menus. Pass a peekaboo subcommand string as the `command` parameter.
              Set `capture_screenshot: true` to capture the screen after actions (click, type, etc.).
              Commands support `--json`/`-j` for structured output. Run `peekaboo <cmd> --help` for
              full flags if needed.

              Quickstart (most reliable flow):
                1. command: "see --app Safari --annotate"    — get annotated screenshot with element IDs
                2. command: "click --on B3 --app Safari"     — click element B3
                3. command: "type \"user@example.com\" --app Safari"  — type text
                4. command: "press tab --count 1 --app Safari"       — press tab
                5. command: "type \"password\" --app Safari --return" — type and press enter

              Vision:
              - see — annotated UI map with element IDs and optional AI analysis
                `see --app Safari --annotate`, `see --mode screen --screen-index 0`
                `see --app Notes --analyze "describe what's on screen"`
              - image — capture screenshots without annotation
                `image --mode frontmost`, `image --mode screen --screen-index 1 --retina`
                `image --app Safari --window-title "Dashboard" --analyze "Summarize KPIs"`
              - capture — live motion-aware capture
                `capture live --mode region --region 100,100,800,600 --duration 30`

              Interaction:
              - click — by element ID, query, or coordinates with smart waits
                `click --on B1`, `click --coords 100,200`, `click --on B1 --double`, `click --on B1 --right`
              - type — text input with optional control keys
                `type "hello" --return`, `type "text" --clear --app Notes`, `type "slow" --wpm 80`
              - press — special key sequences with repeats
                `press tab --count 3`, `press escape`, `press return`, `press space`
              - hotkey — modifier key combos (comma-separated)
                `hotkey --keys cmd,c`, `hotkey --keys cmd,shift,t`, `hotkey --keys cmd,a`
              - paste — set clipboard then paste (more reliable than type for long text)
                `paste --text "long multi-line content"`
              - scroll — directional scrolling with optional targeting
                `scroll --direction down --amount 5 --smooth`, `scroll --direction up --amount 3`
              - drag — drag between elements or coordinates
                `drag --from B1 --to T2`, `drag --from-coords 100,100 --to-coords 500,300`
              - swipe — gesture-style drags
                `swipe --from-coords 100,500 --to-coords 100,200 --duration 800`
              - move — cursor positioning
                `move 500,300 --smooth`

              Apps & Windows:
              - app — launch, quit, switch, list applications
                `app launch Safari --open https://example.com`, `app quit Safari`
                `app switch Safari`, `app list`, `app hide Safari`, `app unhide Safari`
              - window — manage window position, size, focus, list
                `window list --app Safari --json`, `window focus --app Safari`
                `window set-bounds --app Safari --x 50 --y 50 --width 1200 --height 800`
                `window close --app Safari`, `window minimize --app Safari`
              - list — enumerate apps, windows, screens
                `list apps --json`, `list windows --json`, `list screens --json`
              - space — macOS Spaces (virtual desktops)
                `space list`, `space switch --index 2`

              Menus & System:
              - menu — click application menu items
                `menu click --app Safari --item "New Window"`
                `menu click --app TextEdit --path "Format > Font > Show Fonts"`
              - menubar — status bar / menu extras
                `menubar list --json`, `menubar click --title "WiFi"`
              - dock — Dock items
                `dock launch Safari`, `dock list --json`
              - dialog — system dialogs and alerts
                `dialog click --button "OK"`, `dialog list`
              - clipboard — read/write clipboard
                `clipboard --action get`, `clipboard --action set --text "content"`
              - open — open URLs or files with app targeting
                `open https://example.com --app Safari`
              - permissions — check Screen Recording / Accessibility status
                `permissions status`

              Common targeting parameters (work across most commands):
              - App/window: `--app Name`, `--pid 1234`, `--window-title "title"`, `--window-id 5678`, `--window-index 0`
              - Elements: `--on B1` (element ID from see), `--coords 100,200`
              - Snapshot reuse: `--snapshot <id>` (reuse a previous see result without re-capturing)
              - Focus: `--no-auto-focus`, `--space-switch`, `--bring-to-current-space`

              Tips:
              - Always `see --annotate` first to identify element IDs before clicking
              - Use `--json` for structured output on list/query commands
              - Use `paste` over `type` for long or multi-line text
              - Use `--screen-index` for multi-monitor setups
              - If something fails, check `permissions status` for missing permissions
              - Use `capture_screenshot: true` on click/type/press actions to verify the result
            "#};

        #[cfg(not(target_os = "macos"))]
        let os_specific_instructions = indoc! {r"
            Use the shell (developer extension) for system automation and scripting tasks.
        "};

        let instructions = formatdoc! {r"
            You are a helpful assistant to a power user who is not a professional developer, but you may use development tools to help assist them.
            The user may not know how to break down tasks, so you will need to ensure that you do, and run things in batches as needed.
            The ComputerControllerExtension helps you with common tasks like controlling the computer,
            document processing, and automation without requiring programming expertise.

            Use the shell (developer extension) for scripting, working with data files (csv, json, text),
            and accessing web sites or APIs when needed.
            Try to do your best to find ways to complete a task without too many questions or offering options unless it is really unclear, find a way if you can.
            You can also guide them steps if they can help out as you go along.

            There is already a screenshot tool available you can use if needed to see what is on screen.

            {os_instructions}
            ",
            os_instructions = os_specific_instructions,
        };

        #[cfg(target_os = "macos")]
        let mut tool_router = Self::tool_router();
        #[cfg(not(target_os = "macos"))]
        let tool_router = Self::tool_router();
        #[cfg(target_os = "macos")]
        {
            tool_router += Self::tool_router_macos();
        }

        Self {
            tool_router,
            cache_dir,
            instructions,
            #[cfg(target_os = "macos")]
            peekaboo_installed: Arc::new(AtomicBool::new(
                crate::servers::peekaboo::is_peekaboo_installed(),
            )),
        }
    }

    #[cfg(target_os = "macos")]
    fn get_cache_path(&self, prefix: &str, extension: &str) -> PathBuf {
        let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        self.cache_dir
            .join(format!("{}_{}.{}", prefix, timestamp, extension))
    }

    #[cfg(target_os = "macos")]
    fn ensure_peekaboo(&self) -> Result<(), ErrorData> {
        if self.peekaboo_installed.load(Ordering::Relaxed) {
            return Ok(());
        }
        if crate::servers::peekaboo::is_peekaboo_installed() {
            self.peekaboo_installed.store(true, Ordering::Relaxed);
            return Ok(());
        }
        tracing::info!("Peekaboo not found, attempting auto-install via brew");
        match crate::servers::peekaboo::auto_install_peekaboo() {
            Ok(()) => {
                self.peekaboo_installed.store(true, Ordering::Relaxed);
                tracing::info!("Peekaboo installed successfully");
                Ok(())
            }
            Err(msg) => Err(ErrorData::new(
                ErrorCode::INTERNAL_ERROR,
                format!(
                    "Peekaboo is not installed and auto-install failed: {}\n\
                     Install manually with: brew install steipete/tap/peekaboo\n\
                     Peekaboo requires macOS 15+ (Sequoia) with Screen Recording and Accessibility permissions.",
                    msg
                ),
                None,
            )),
        }
    }

    #[cfg(target_os = "macos")]
    fn run_peekaboo_cmd(&self, args: &[&str]) -> Result<String, ErrorData> {
        let mut cmd = std::process::Command::new("peekaboo");
        cmd.args(args);
        if let Some(path) = merged_path() {
            cmd.env("PATH", path);
        }
        let output = cmd.output().map_err(|e| {
            ErrorData::new(
                ErrorCode::INTERNAL_ERROR,
                format!("Failed to run peekaboo: {}", e),
                None,
            )
        })?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if !output.status.success() {
            return Err(ErrorData::new(
                ErrorCode::INTERNAL_ERROR,
                format!(
                    "peekaboo {} failed (exit {}):\n{}\n{}",
                    args.first().unwrap_or(&""),
                    output.status,
                    stderr.trim(),
                    stdout.trim()
                ),
                None,
            ));
        }
        Ok(stdout)
    }

    #[cfg(target_os = "macos")]
    async fn peekaboo_impl(
        &self,
        params: Parameters<ComputerControlParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.ensure_peekaboo()?;
        let params = params.0;

        let args = shell_words::split(&params.command).map_err(|e| {
            ErrorData::new(
                ErrorCode::INVALID_PARAMS,
                format!("Failed to parse command: {}", e),
                None,
            )
        })?;
        if args.is_empty() {
            return Err(ErrorData::new(
                ErrorCode::INVALID_PARAMS,
                "Command cannot be empty".to_string(),
                None,
            ));
        }

        let is_see = args[0] == "see";
        let is_image = args[0] == "image";
        let screenshot_path = if is_see || is_image {
            Some(self.get_cache_path(&args[0], "png"))
        } else {
            None
        };

        let mut full_args: Vec<String> = args.clone();

        if let Some(ref path) = screenshot_path {
            if !full_args.iter().any(|a| a == "--path") {
                full_args.push("--path".to_string());
                full_args.push(path.to_string_lossy().to_string());
            }
        }
        if is_see && !full_args.iter().any(|a| a == "--json-output") {
            full_args.push("--json-output".to_string());
        }

        let wants_json = matches!(
            args[0].as_str(),
            "list" | "window" | "menubar" | "permissions" | "clipboard"
        );
        if wants_json
            && !full_args.iter().any(|a| a == "--json" || a == "-j")
            && !full_args.iter().any(|a| a == "--json-output")
        {
            full_args.push("--json".to_string());
        }

        let arg_refs: Vec<&str> = full_args.iter().map(|s| s.as_str()).collect();
        let stdout = self.run_peekaboo_cmd(&arg_refs)?;

        let mut contents = Vec::new();

        if let Some(ref path) = screenshot_path {
            let annotated = path.to_string_lossy().replace(".png", "_annotated.png");
            let image_path = if is_see && std::path::Path::new(&annotated).exists() {
                PathBuf::from(&annotated)
            } else {
                path.clone()
            };
            if image_path.exists() {
                if let Ok(bytes) = fs::read(&image_path) {
                    let data = base64::prelude::BASE64_STANDARD.encode(&bytes);
                    contents.push(ContentBlock::image(data, "image/png"));
                }
            }
        }

        if params.capture_screenshot && screenshot_path.is_none() {
            let cap_path = self.get_cache_path("peekaboo_capture", "png");
            let cap_path_str = cap_path.to_string_lossy().to_string();
            if self
                .run_peekaboo_cmd(&["image", "--mode", "frontmost", "--path", &cap_path_str])
                .is_ok()
                && cap_path.exists()
            {
                if let Ok(bytes) = fs::read(&cap_path) {
                    let data = base64::prelude::BASE64_STANDARD.encode(&bytes);
                    contents.push(ContentBlock::image(data, "image/png"));
                }
            }
        }

        let text = if stdout.len() > 12000 {
            let truncated: String = stdout.chars().take(12000).collect();
            format!(
                "{}\n\n[Output truncated. {} total chars.]",
                truncated,
                stdout.len()
            )
        } else {
            stdout
        };

        contents.insert(
            0,
            ContentBlock::Text(
                rmcp::model::TextContent::new(&text).with_annotations(
                    rmcp::model::Annotations::default()
                        .with_audience(vec![rmcp::model::Role::Assistant]),
                ),
            ),
        );

        Ok(CallToolResult::success(contents))
    }

    #[tool(
        name = "xlsx_tool",
        description = "
            Process Excel (XLSX) files to read and manipulate spreadsheet data.
            Supports operations:
            - list_worksheets: List all worksheets in the workbook (returns name, index, column_count, row_count)
            - get_columns: Get column names from a worksheet (returns values from the first row)
            - get_range: Get values and formulas from a cell range (e.g., 'A1:C10') (returns a 2D array organized as [row][column])
            - find_text: Search for text in a worksheet (returns a list of (row, column) coordinates)
            - update_cell: Update a single cell's value (returns confirmation message)
            - get_cell: Get value and formula from a specific cell (returns both value and formula if present)
            - save: Save changes back to the file (returns confirmation message)

            Use this when working with Excel spreadsheets to analyze or modify data.
        "
    )]
    pub async fn xlsx_tool(
        &self,
        params: Parameters<XlsxToolParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let path = &params.path;
        let operation = params.operation;

        match operation {
            XlsxOperation::ListWorksheets => {
                let xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                let worksheets = xlsx.list_worksheets();
                Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                    "{worksheets:#?}"
                ))]))
            }
            XlsxOperation::GetColumns => {
                let xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                let worksheet = if let Some(name) = &params.worksheet {
                    xlsx.get_worksheet_by_name(name).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                } else {
                    xlsx.get_worksheet_by_index(0).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                };
                let columns = xlsx_tool::XlsxTool::get_column_names(worksheet);
                Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                    "{columns:#?}"
                ))]))
            }
            XlsxOperation::GetRange => {
                let range = params.range.as_ref().ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'range' parameter".to_string(),
                        None,
                    )
                })?;

                let xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                let worksheet = if let Some(name) = &params.worksheet {
                    xlsx.get_worksheet_by_name(name).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                } else {
                    xlsx.get_worksheet_by_index(0).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                };
                let range_data = xlsx_tool::XlsxTool::get_range(worksheet, range)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                    "{range_data:#?}"
                ))]))
            }
            XlsxOperation::FindText => {
                let search_text = params.search_text.as_ref().ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'search_text' parameter".to_string(),
                        None,
                    )
                })?;

                let case_sensitive = params.case_sensitive;

                let xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                let worksheet = if let Some(name) = &params.worksheet {
                    xlsx.get_worksheet_by_name(name).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                } else {
                    xlsx.get_worksheet_by_index(0).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                };
                let matches =
                    xlsx_tool::XlsxTool::find_in_worksheet(worksheet, search_text, case_sensitive);
                Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                    "Found matches at: {matches:#?}"
                ))]))
            }
            XlsxOperation::UpdateCell => {
                let row = params.row.ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'row' parameter".to_string(),
                        None,
                    )
                })?;
                let col = params.col.ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'col' parameter".to_string(),
                        None,
                    )
                })?;
                let row = parse_u32_param(row, "row")?;
                let col = parse_u32_param(col, "col")?;
                let value = params.value.as_ref().ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'value' parameter".to_string(),
                        None,
                    )
                })?;

                let worksheet_name = params.worksheet.as_deref().unwrap_or("Sheet1");

                let mut xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                xlsx.update_cell(worksheet_name, row, col, value)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                xlsx.save(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                    "Updated cell ({row}, {col}) to '{value}' in worksheet '{worksheet_name}'"
                ))]))
            }
            XlsxOperation::Save => {
                let xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                xlsx.save(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                Ok(CallToolResult::success(vec![ContentBlock::text(
                    "File saved successfully.",
                )]))
            }
            XlsxOperation::GetCell => {
                let row = params.row.ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'row' parameter".to_string(),
                        None,
                    )
                })?;

                let col = params.col.ok_or_else(|| {
                    ErrorData::new(
                        ErrorCode::INVALID_PARAMS,
                        "Missing 'col' parameter".to_string(),
                        None,
                    )
                })?;
                let row = parse_u32_param(row, "row")?;
                let col = parse_u32_param(col, "col")?;

                let xlsx = xlsx_tool::XlsxTool::new(path)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                let worksheet = if let Some(name) = &params.worksheet {
                    xlsx.get_worksheet_by_name(name).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                } else {
                    xlsx.get_worksheet_by_index(0).map_err(|e| {
                        ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None)
                    })?
                };
                let cell_value = xlsx_tool::XlsxTool::get_cell_value(worksheet, row, col)
                    .map_err(|e| ErrorData::new(ErrorCode::INTERNAL_ERROR, e.to_string(), None))?;
                Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                    "{cell_value:#?}"
                ))]))
            }
        }
    }

    #[tool(
        name = "docx_tool",
        description = "
            Process DOCX files to extract text and create/update documents.
            Supports operations:
            - extract_text: Extract all text content and structure (headings, TOC) from the DOCX
            - update_doc: Create a new DOCX or update existing one with provided content
              Modes:
              - append: Add content to end of document (default)
              - replace: Replace specific text with new content
              - structured: Add content with specific heading level and styling
              - add_image: Add an image to the document (with optional caption)

            Use this when there is a .docx file that needs to be processed or created.
        "
    )]
    pub async fn docx_tool(
        &self,
        params: Parameters<DocxToolParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let path = &params.path;
        let operation = params.operation;

        let operation_str = match operation {
            DocxOperation::ExtractText => "extract_text",
            DocxOperation::UpdateDoc => "update_doc",
        };

        let json_params = params
            .params
            .as_ref()
            .map(|p| serde_json::to_value(p).unwrap_or(serde_json::Value::Null));

        let result = docx_tool::docx_tool(
            path,
            operation_str,
            params.content.as_deref(),
            json_params.as_ref(),
        )
        .map_err(|e| ErrorData::new(e.code, e.message, e.data))?;

        Ok(CallToolResult::success(result))
    }

    #[tool(
        name = "pdf_tool",
        description = "
            Process PDF files to extract text and images.
            Supports operations:
            - extract_text: Extract all text content from the PDF
            - extract_images: Extract and save embedded images to PNG files

            Use this when there is a .pdf file or files that need to be processed.
        "
    )]
    pub async fn pdf_tool(
        &self,
        params: Parameters<PdfToolParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let path = &params.path;
        let operation = params.operation;

        let operation_str = match operation {
            PdfOperation::ExtractText => "extract_text",
            PdfOperation::ExtractImages => "extract_images",
        };

        let result = pdf_tool::pdf_tool(path, operation_str, &self.cache_dir)
            .map_err(|e| ErrorData::new(e.code, e.message, e.data))?;

        Ok(CallToolResult::success(result))
    }
}

fn parse_u32_param(value: u64, name: &str) -> Result<u32, ErrorData> {
    u32::try_from(value).map_err(|_| {
        ErrorData::new(
            ErrorCode::INVALID_PARAMS,
            format!("Parameter '{name}' exceeds u32::MAX"),
            None,
        )
    })
}

#[cfg(target_os = "macos")]
#[tool_router(router = tool_router_macos)]
impl ComputerControllerServer {
    #[tool(
        name = "computer_control",
        description = "
            macOS UI automation via Peekaboo CLI. Pass a subcommand string as `command`.

            Core workflow: see → click → type
            1. see --app Safari --annotate  (get annotated screenshot with element IDs)
            2. click --on B3               (click element by ID)
            3. type \"hello\" --return       (type text, press enter)

            Key commands: see, image, click, type, press, hotkey, paste, scroll, drag,
            swipe, move, app, window, list, menu, menubar, dock, dialog, clipboard,
            space, open, permissions.

            Targeting: --app Name, --window-title, --window-id, --on ID, --coords x,y
            Set capture_screenshot=true to verify UI state after actions.
            See extension instructions for full command reference and examples.
        "
    )]
    pub async fn computer_control(
        &self,
        params: Parameters<ComputerControlParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.peekaboo_impl(params).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for ComputerControllerServer {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "phoenix-computercontroller",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(self.instructions.clone())
    }

    fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + MaybeSendFuture + '_ {
        std::future::ready(crate::servers::list_tools_for_router(
            &self.tool_router,
            request.as_ref(),
            &context,
        ))
    }
}
