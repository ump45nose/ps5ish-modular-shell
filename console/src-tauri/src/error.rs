use serde::{Deserialize, Serialize};
use shell_core::error::{CoreError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
}
impl From<CoreError> for IpcError {
    fn from(error: CoreError) -> Self {
        // Only exact, known domain messages are translated. Never forward arbitrary port text.
        let domain_message = match error.message.as_str() {
            "Display is managed by a game transaction" | "Active game owns overrides" => {
                Some("显示或游戏设置由当前会话管理，请结束游戏后重试恢复。")
            }
            "An override transaction already exists" => {
                Some("上次游戏设置尚未恢复，请先在恢复状态中处理待办，再应用新的游戏设置。")
            }
            "Configured display unavailable" => {
                Some("游戏指定的显示器或模式不可用，请接回原显示器或修改游戏显示配置。")
            }
            "Previous session cleanup is incomplete" => {
                Some("上次游戏会话尚未清理完成，请稍后重试启动。")
            }
            "Display mode did not apply" | "HDR did not apply" => {
                Some("显示设置未生效，请检查显示器连接及模式支持；恢复状态可在设置中重试。")
            }
            "Controller is not connected" => Some("手柄未连接，请重新连接后重试。"),
            "Game installation is unavailable" => {
                Some("此游戏无法从外壳安装，请打开对应平台客户端安装。")
            }
            "Game not found" | "Unknown game" => Some("游戏已不在资料库中，请刷新资料库。"),
            "Confirmation is not valid" => Some("确认已失效，请重新发起操作并确认。"),
            "Launch task failed" => Some("启动任务失败，请重试；若仍失败，请检查游戏启动配置。"),
            "Sleep preparation failed" => Some("休眠准备未完成，请稍后重试。"),
            _ => None,
        };
        let message = domain_message.unwrap_or(match error.code {
            ErrorCode::InvalidArgument => "请求参数无效，请检查输入。",
            ErrorCode::NotFound => "目标已不存在，请刷新后重试。",
            ErrorCode::AccessDenied => "没有此操作的权限，请检查授权。",
            ErrorCode::FileBusy => "数据正在使用中，请稍后重试。",
            ErrorCode::Corrupt => "保存的数据已损坏，请保留数据并检查备份。",
            ErrorCode::FutureSchema => "保存的数据来自较新版本，请升级应用后重试。",
            ErrorCode::Unsupported => "当前设备或平台不支持此操作。",
            ErrorCode::StaleSession => "游戏会话已变化，请刷新后重试。",
            ErrorCode::OwnershipUnknown => "无法确认目标进程归属；请在游戏或系统中操作。",
            ErrorCode::Io => "无法完成数据或系统操作，请检查可用空间、设备连接和访问权限后重试。",
            ErrorCode::Network => "网络请求失败，请检查网络连接后重试。",
        });
        Self {
            code: error.code,
            message: message.into(),
            retryable: error.retryable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_domain_failures_explain_next_action_without_changing_codes() {
        let error = IpcError::from(CoreError::new(
            ErrorCode::FileBusy,
            "Display is managed by a game transaction",
            true,
        ));
        assert!(error.message.contains("结束游戏"));
        assert_eq!(error.code, ErrorCode::FileBusy);
        let raw = IpcError::from(CoreError::new(
            ErrorCode::FileBusy,
            "Display is managed by a game transaction secret=token",
            true,
        ));
        assert!(!raw.message.contains("token"));
    }
    #[test]
    fn raw_errors_never_cross_ipc() {
        for code in [
            ErrorCode::InvalidArgument,
            ErrorCode::NotFound,
            ErrorCode::AccessDenied,
            ErrorCode::FileBusy,
            ErrorCode::Corrupt,
            ErrorCode::FutureSchema,
            ErrorCode::Unsupported,
            ErrorCode::StaleSession,
            ErrorCode::OwnershipUnknown,
            ErrorCode::Io,
            ErrorCode::Network,
        ] {
            let error = IpcError::from(CoreError::new(
                code,
                r"secret=token C:\Users\private\data.json",
                true,
            ));
            assert_eq!(error.code, code);
            assert!(error.retryable);
            assert!(!error.message.contains("secret"));
            assert!(!error.message.contains("private"));
            assert!(!error.message.contains("C:"));
        }
    }
}
