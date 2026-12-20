//! Native app services, isolated from shared business commands.
use crate::{
    dto::{AppInfo, NotificationInput, QuitEvent, ZoomView},
    error::{AppError, AppResult},
    host::{AppHandle, Event, State},
    state::AppState,
};

pub fn app_info(app: AppHandle, _state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: app.package_info().version.clone(),
        platform: crate::platform::platform(),
        mica: false,
        local_user: String::new(),
        device_name: crate::platform::system::device_name(),
        package_manager: None,
        installs_on_quit: false,
        zoom: None,
    }
}

pub fn activity_ping(state: State<'_, AppState>) {
    state.touch_activity();
}

pub async fn app_quit(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    request_quit(app, state.ai.unfinished()).await
}

pub(crate) async fn request_quit(app: AppHandle, conversations: Vec<String>) -> AppResult<()> {
    if conversations.is_empty() {
        app_quit_confirmed(app).await
    } else {
        QuitEvent { conversations }.emit(&app)
    }
}

pub async fn app_quit_confirmed(app: AppHandle) -> AppResult<()> {
    app.service("app_quit", serde_json::Value::Null)
        .await
        .map(|_| ())
}

pub async fn notification_show(app: AppHandle, notification: NotificationInput) -> AppResult<()> {
    app.service(
        "notification_show",
        serde_json::json!({
            "title": notification.title,
            "body": notification.body,
            "target": notification.target,
        }),
    )
    .await
    .map(|_| ())
}

pub async fn save_text_file(app: AppHandle, path: String, contents: String) -> AppResult<()> {
    app.service(
        "save_text_file",
        serde_json::json!({"path":path,"contents":contents}),
    )
    .await
    .map(|_| ())
}

pub async fn window_zoom(app: AppHandle, percent: u32) -> AppResult<ZoomView> {
    let result = app
        .service("window_zoom", serde_json::json!({ "percent": percent }))
        .await?;
    serde_json::from_value(result).map_err(|_| AppError::internal("Invalid zoom result"))
}
