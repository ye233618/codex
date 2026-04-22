use std::sync::Arc;

use codex_agent_identity::AgentIdentityKey;
use codex_agent_identity::AgentRuntimeId;
use codex_agent_identity::AgentTaskAuthorizationTarget;
use codex_agent_identity::AgentTaskId;
use codex_agent_identity::AgentTaskKind;
use codex_agent_identity::RegisteredAgentTask;
use codex_agent_identity::authorization_header_for_agent_task;
use codex_agent_identity::authorization_header_for_registered_task;
use codex_api::AuthProvider;
use codex_api::SharedAuthProvider;
use codex_login::AuthManager;
use codex_login::CodexAuth;
use codex_model_provider_info::ModelProviderInfo;
use codex_protocol::protocol::SessionAgentTask;
use codex_protocol::protocol::SessionAgentTaskKind;
use http::HeaderMap;
use http::HeaderValue;

use crate::bearer_auth_provider::BearerAuthProvider;

#[derive(Clone, Debug)]
struct AgentIdentityAuthProvider {
    auth: codex_login::auth::AgentIdentityAuth,
    task: Option<SessionAgentTask>,
}

impl AuthProvider for AgentIdentityAuthProvider {
    fn add_auth_headers(&self, headers: &mut HeaderMap) {
        let record = self.auth.record();
        let header_value = match self.task.as_ref() {
            Some(task) => authorization_header_for_registered_task(
                AgentIdentityKey {
                    agent_runtime_id: &record.agent_runtime_id,
                    private_key_pkcs8_base64: &record.agent_private_key,
                },
                &registered_agent_task_from_session_task(task),
            )
            .map_err(std::io::Error::other),
            None => self
                .auth
                .process_task_id()
                .ok_or_else(|| {
                    std::io::Error::other("agent identity process task is not initialized")
                })
                .and_then(|task_id| {
                    authorization_header_for_agent_task(
                        AgentIdentityKey {
                            agent_runtime_id: &record.agent_runtime_id,
                            private_key_pkcs8_base64: &record.agent_private_key,
                        },
                        AgentTaskAuthorizationTarget {
                            agent_runtime_id: &record.agent_runtime_id,
                            task_id,
                        },
                    )
                    .map_err(std::io::Error::other)
                }),
        };

        if let Ok(header_value) = header_value
            && let Ok(header) = HeaderValue::from_str(&header_value)
        {
            let _ = headers.insert(http::header::AUTHORIZATION, header);
        }

        if let Ok(header) = HeaderValue::from_str(self.auth.account_id()) {
            let _ = headers.insert("ChatGPT-Account-ID", header);
        }

        if self.auth.is_fedramp_account() {
            let _ = headers.insert("X-OpenAI-Fedramp", HeaderValue::from_static("true"));
        }
    }
}

fn registered_agent_task_from_session_task(task: &SessionAgentTask) -> RegisteredAgentTask {
    RegisteredAgentTask::new(
        AgentRuntimeId::new(task.agent_runtime_id.clone()),
        AgentTaskId::new(task.task_id.clone()),
        match task.kind {
            SessionAgentTaskKind::Thread => AgentTaskKind::Thread,
            SessionAgentTaskKind::Background => AgentTaskKind::Background,
        },
    )
}

// Some providers are meant to send no auth headers. Examples include local OSS
// providers and custom test providers with `requires_openai_auth = false`.
#[derive(Clone, Debug)]
struct UnauthenticatedAuthProvider;

impl AuthProvider for UnauthenticatedAuthProvider {
    fn add_auth_headers(&self, _headers: &mut HeaderMap) {}
}

pub fn unauthenticated_auth_provider() -> SharedAuthProvider {
    Arc::new(UnauthenticatedAuthProvider)
}

/// Returns the provider-scoped auth manager when this provider uses command-backed auth.
///
/// Providers without custom auth continue using the caller-supplied base manager, when present.
pub(crate) fn auth_manager_for_provider(
    auth_manager: Option<Arc<AuthManager>>,
    provider: &ModelProviderInfo,
) -> Option<Arc<AuthManager>> {
    match provider.auth.clone() {
        Some(config) => Some(AuthManager::external_bearer_only(config)),
        None => auth_manager,
    }
}

pub(crate) fn resolve_provider_auth(
    auth: Option<&CodexAuth>,
    provider: &ModelProviderInfo,
) -> codex_protocol::error::Result<SharedAuthProvider> {
    if let Some(auth) = bearer_auth_for_provider(provider)? {
        return Ok(Arc::new(auth));
    }

    Ok(match auth {
        Some(auth) => auth_provider_from_auth(auth),
        None => unauthenticated_auth_provider(),
    })
}

fn bearer_auth_for_provider(
    provider: &ModelProviderInfo,
) -> codex_protocol::error::Result<Option<BearerAuthProvider>> {
    if let Some(api_key) = provider.api_key()? {
        return Ok(Some(BearerAuthProvider::new(api_key)));
    }

    if let Some(token) = provider.experimental_bearer_token.clone() {
        return Ok(Some(BearerAuthProvider::new(token)));
    }

    Ok(None)
}

/// Builds request-header auth for a first-party Codex auth snapshot.
pub fn auth_provider_from_auth(auth: &CodexAuth) -> SharedAuthProvider {
    match auth {
        CodexAuth::AgentIdentity(auth) => Arc::new(AgentIdentityAuthProvider {
            auth: auth.clone(),
            task: None,
        }),
        CodexAuth::ApiKey(_) | CodexAuth::Chatgpt(_) | CodexAuth::ChatgptAuthTokens(_) => {
            Arc::new(BearerAuthProvider {
                token: auth.get_token().ok(),
                account_id: auth.get_account_id(),
                is_fedramp_account: auth.is_fedramp_account(),
            })
        }
    }
}

pub fn auth_provider_from_agent_task(
    auth: codex_login::auth::AgentIdentityAuth,
    task: SessionAgentTask,
) -> SharedAuthProvider {
    Arc::new(AgentIdentityAuthProvider {
        auth,
        task: Some(task),
    })
}

pub async fn background_auth_provider_from_auth(
    auth: &CodexAuth,
    chatgpt_base_url: Option<String>,
) -> std::io::Result<SharedAuthProvider> {
    match auth {
        CodexAuth::AgentIdentity(auth) => {
            background_auth_provider_from_agent_identity_auth(auth.clone(), chatgpt_base_url).await
        }
        CodexAuth::ApiKey(_) | CodexAuth::Chatgpt(_) | CodexAuth::ChatgptAuthTokens(_) => {
            Ok(auth_provider_from_auth(auth))
        }
    }
}

pub async fn background_auth_provider_from_agent_identity_auth(
    auth: codex_login::auth::AgentIdentityAuth,
    chatgpt_base_url: Option<String>,
) -> std::io::Result<SharedAuthProvider> {
    auth.ensure_background_task(chatgpt_base_url).await?;
    let task_id = auth.background_task_id().ok_or_else(|| {
        std::io::Error::other("agent identity background task is not initialized")
    })?;
    Ok(auth_provider_from_agent_task(
        auth.clone(),
        SessionAgentTask {
            agent_runtime_id: auth.record().agent_runtime_id.clone(),
            task_id: task_id.to_string(),
            kind: SessionAgentTaskKind::Background,
        },
    ))
}

#[cfg(test)]
mod tests {
    use codex_agent_identity::generate_agent_key_material;
    use codex_login::auth::AgentIdentityAuthRecord;
    use codex_model_provider_info::WireApi;
    use codex_model_provider_info::create_oss_provider_with_base_url;
    use codex_protocol::account::PlanType;
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn unauthenticated_auth_provider_adds_no_headers() {
        let provider =
            create_oss_provider_with_base_url("http://localhost:11434/v1", WireApi::Responses);
        let auth = resolve_provider_auth(/*auth*/ None, &provider).expect("auth should resolve");

        assert!(auth.to_auth_headers().is_empty());
    }

    #[test]
    fn agent_task_auth_provider_preserves_account_routing_headers() {
        let key_material = generate_agent_key_material().expect("generate key material");
        let auth = codex_login::auth::AgentIdentityAuth::new(AgentIdentityAuthRecord {
            agent_runtime_id: "agent-runtime-1".to_string(),
            agent_private_key: key_material.private_key_pkcs8_base64,
            account_id: "account-1".to_string(),
            chatgpt_user_id: "user-1".to_string(),
            email: "agent@example.com".to_string(),
            plan_type: PlanType::Plus,
            chatgpt_account_is_fedramp: true,
            registered_at: None,
        });
        let provider = auth_provider_from_agent_task(
            auth,
            SessionAgentTask {
                agent_runtime_id: "agent-runtime-1".to_string(),
                task_id: "background-task-1".to_string(),
                kind: SessionAgentTaskKind::Background,
            },
        );

        let headers = provider.to_auth_headers();

        assert!(
            headers
                .get(http::header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.starts_with("AgentAssertion "))
        );
        assert_eq!(
            headers
                .get("ChatGPT-Account-ID")
                .and_then(|value| value.to_str().ok()),
            Some("account-1")
        );
        assert_eq!(
            headers
                .get("X-OpenAI-Fedramp")
                .and_then(|value| value.to_str().ok()),
            Some("true")
        );
    }
}
