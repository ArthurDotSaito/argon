use argon_core::{ChatSendKey, PrRef, ReviewEvent, SessionKind, Severity};

use super::activity::ActivitySummary;
use super::card_status::{CardStatus, SessionFilter};

pub const PANEL_TITLE: &str = "Agentes";
pub const REVIEW_PR: &str = "Nova review";
pub const OPEN_PR: &str = "Abrir PR";
pub const SUMMARIZE_PR: &str = "Summarize";
pub const PLAN_ISSUE: &str = "Novo plano";
pub const OPEN_ISSUE: &str = "Abrir issue";
pub const COLUMN_STATUS: &str = "Status";
pub const COLUMN_AGENT: &str = "Agente e modelo";
pub const COLUMN_FINDINGS: &str = "Achados";
pub const COLUMN_TIME: &str = "Tempo";
pub const NO_COUNTS: &str = "—";
pub const NO_SESSIONS: &str = "Nenhuma sessão de agente ainda.";
pub const NO_SESSIONS_IN_FILTER: &str = "Nenhuma sessão neste filtro.";
pub const LOADING_SESSIONS: &str = "carregando sessões…";
pub const SESSION_ENDED: &str = "Sessão encerrada — transcript somente leitura";
pub const SESSION_TAB_FALLBACK: &str = "Sessão";
pub const SESSION_DETAILS: &str = "Detalhes da sessão";
pub const CHAT_ZOOM_OUT: &str = "Diminuir o zoom do chat";
pub const CHAT_ZOOM_IN: &str = "Aumentar o zoom do chat";
pub const CHAT_ZOOM_OUT_LABEL: &str = "A−";
pub const CHAT_ZOOM_IN_LABEL: &str = "A+";
pub const CHAT_POSITION: &str = "Posição do chat";
pub const CHAT_SIDE_RIGHT: &str = "Chat à direita";
pub const CHAT_SIDE_BOTTOM: &str = "Chat embaixo";
pub const CHAT_SIDE_TAB: &str = "Chat em aba inteira";
pub const CHAT_DOCK_LEFT: &str = "Dock à esquerda";
pub const CHAT_DOCK_BOTTOM: &str = "Dock embaixo";
pub const CHAT_DOCK_RIGHT: &str = "Dock à direita";
pub const LOADING_TRANSCRIPT: &str = "carregando transcript…";
pub const THINKING: &str = "pensando…";
pub const THINKING_NOW: &str = "Pensando…";
pub const SUBAGENT_TAG: &str = "subagente";
pub const SUBAGENT_NOW: &str = "agora: ";
pub const THOUGHT: &str = "Pensamento";
pub const INITIAL_PROMPT: &str = "Prompt inicial";
pub const SHOW_OUTPUT: &str = "mostrar saída";
pub const HIDE_OUTPUT: &str = "ocultar saída";
pub const SHOW_ALL: &str = "mostrar tudo";
pub const SHOW_LESS: &str = "mostrar menos";
pub const ATTACH_IMAGE: &str = "Anexar imagem";
pub use argon_agents::IMAGES_UNSUPPORTED;
pub const IMAGE_TOO_LARGE: &str = "Imagem maior que 5 MB";
pub const TOO_MANY_IMAGES: &str = "Máximo de 8 imagens por mensagem";
pub const REMOVE_ATTACHMENT: &str = "Remover imagem";
pub const PICK_IMAGES: &str = "Escolha as imagens";
pub const PLAN: &str = "Plano";
pub const PERMISSION_TITLE: &str = "O agente pede permissão";
pub const PERMISSION_EXPIRED: &str = "Pedido encerrado";
pub const LOGIN_TITLE: &str = "O agente precisa de login";
pub const COPY_COMMAND: &str = "Copiar comando";
pub const REVIEW_COMMENT_TITLE: &str = "Comentário sugerido para o PR";
pub const VERDICT_APPROVE: &str = "Approve";
pub const VERDICT_REQUEST_CHANGES: &str = "Request changes";
pub const VERDICT_COMMENT: &str = "Comment";
pub const USE_IN_REVIEW: &str = "Usar no review";
pub const SENT_TO_REVIEW: &str = "Levado ao review";
pub const COPY_COMMENT: &str = "Copiar";
pub const COMMENT_COPIED: &str = "Copiado";
pub const ADD_AS_DRAFT: &str = "Adicionar como comentário pendente";
pub const IGNORE: &str = "Ignorar";
pub const IGNORED: &str = "Ignorado";
pub const SHOW_IN_DIFF: &str = "Ver no diff";
pub const ADDED: &str = "Adicionado à review ✓";
pub const JOINT: &str = "conjunto";
pub const SESSION_PR: &str = "PR da sessão";
pub const NO_FINDINGS: &str = "O agente não reportou achados.";
pub const SUGGESTION: &str = "sugestão";

pub fn composer_placeholder(key: ChatSendKey) -> &'static str {
    match key {
        ChatSendKey::Enter => "Pergunte ao agente…  (Enter envia, Shift+Enter quebra linha)",
        ChatSendKey::CtrlEnter => "Pergunte ao agente…  (Ctrl+Enter envia)",
    }
}

pub fn send_shortcut(key: ChatSendKey) -> &'static str {
    match key {
        ChatSendKey::Enter => "Enter",
        ChatSendKey::CtrlEnter => "Ctrl+Enter",
    }
}

pub const SEND: &str = "Enviar";
pub const STOP: &str = "Parar";
pub const REFERENCE: &str = "Referenciar a linha selecionada no diff";
pub const NO_LINE_SELECTED: &str = "Selecione uma linha no diff do PR para referenciar";
pub const DRAFTS_ONLY: &str = "só rascunhos";
pub const BUSY: &str = "Aguarde o turno atual terminar";
pub const PERMISSION_MODE_TOOLTIP: &str = "Modo de permissão desta sessão";
pub const PERMISSION_MODE_TURN_HINT: &str = "Ampliar permissões pode valer só a partir da próxima pergunta. No Codex, sair do Acesso total interrompe o turno.";
pub const FULL_ACCESS_TITLE: &str = "Ativar acesso total?";
pub const FULL_ACCESS_CONFIRM: &str = "Ativar acesso total";
pub use super::labels::SERVICES_UNAVAILABLE;
pub const UNKNOWN_PR: &str = "PR fora da inbox";
pub const UNKNOWN_ISSUE: &str = "Issue fora da inbox";
pub const YOU: &str = "você";
pub const CONTINUE: &str = "Continuar";
pub const OUT_OF_DIFF: &str = "Linha fora do diff — abra no diff e comente manualmente";
pub const OPEN_LINK_TITLE: &str = "Abrir link externo?";
pub const OPEN_LINK: &str = "Abrir";
pub const RETRY: &str = "Tentar continuar";
pub const RESUMING: &str = "retomando…";
pub const ARCHIVE: &str = "Arquivar";
pub const ARCHIVE_TOOLTIP: &str = "Arquivar sessão (remove o worktree, mantém o transcript)";
pub const ARCHIVE_TITLE: &str = "Arquivar sessão?";
pub const ARCHIVE_MESSAGE: &str = "O agente é encerrado e o worktree desta sessão é removido. O transcript continua em Arquivadas.";
pub const HEAD_MOVED: &str = "O PR recebeu commits novos desde esta sessão";
pub const NO_ACP_SESSION: &str = "esta sessão não tem id ACP para retomar";
pub const WORKTREE_GONE: &str = "o worktree desta sessão foi removido";
pub const SESSION_ARCHIVED: &str = "esta sessão foi arquivada";
pub const SESSION_MISSING: &str = "sessão não encontrada no banco local";
pub const PROPERTY_STATUS: &str = "Status";
pub const PROPERTY_TIME: &str = "Tempo";
pub const PROPERTY_PR: &str = "PR";
pub const PROPERTY_ISSUE: &str = "Issue";
pub const PROPERTY_AGENT: &str = "Agente";
pub const PROPERTY_MODEL: &str = "Modelo";
pub const PROPERTY_PERMISSION: &str = "Permissão";
pub const PROPERTY_FINDINGS: &str = "Achados";
pub const PROPERTY_KIND: &str = "Tipo";
pub const PROPERTY_PROJECT: &str = "Projeto";
pub const PROPERTY_RELATED: &str = "Relacionados";
pub const READ_GROUP: &str = "O que foi lido";
pub const SUMMARY: &str = "Resumo";
pub const SUMMARY_LOADING: &str = "carregando o resumo…";
pub const COPY_SUMMARY: &str = "Copiar";
pub const VIEW_PROJECT: &str = "Ver projeto";
pub const RELATED_TAG: &str = "relacionado";
pub const PROJECT_REREAD: &str = "relido nesta sessão";
pub const PROJECT_SAVED: &str = "visão salva";
pub const PROJECT_NONE: &str = "sem visão salva";
pub const PROJECT_REREAD_NOTE: &str = "projeto relido nesta sessão";
pub const PROJECT_UPDATED_AFTER: &str = "A visão do projeto foi atualizada depois deste resumo.";

pub const EDIT_PLAN: &str = "Editar";
pub const EDIT_PLAN_CAPTION: &str = "Editando o plano — o texto salvo é o que será publicado";
pub const PUBLISH_PLAN: &str = "Publicar na issue";
pub const PUBLISHED_PLAN: &str = "Publicado · ver no GitHub";
pub const PLAN_EDITED: &str = "editado por você";
pub const NEW_PLAN_VERSION: &str = "O agente gerou uma nova versão do plano";
pub const USE_NEW_VERSION: &str = "Usar a nova versão";
pub const KEEP_MINE: &str = "Manter a minha";
pub const PLAN_LOADING: &str = "carregando o plano…";
pub const PLAN_CHANGED: &str = "O rascunho mudou; confira antes de publicar.";

pub const CONTEXT_FINDINGS: &str = "Achados";
pub const CONTEXT_FINDINGS_EMPTY: &str = "Entram aqui conforme o agente encontra.";
pub const CONTEXT_FILES_READ: &str = "Arquivos lidos pelo agente";
pub const CONTEXT_OPEN_PR: &str = "Abrir o PR";
pub const CONTEXT_OPEN_ISSUE: &str = "Abrir a issue";
pub const PEEK_OPEN_IN_PR: &str = "Abrir no PR";
pub const PEEK_CLOSE: &str = "Fechar o trecho";
pub const PEEK_LOADING: &str = "Carregando o diff…";
pub const PEEK_UNAVAILABLE: &str = "Diff indisponível: o PR não está na inbox.";
pub const PEEK_FAILED: &str = "Não foi possível carregar o diff.";
pub const PEEK_RETRY: &str = "Tentar de novo";
pub const PEEK_NOT_IN_DIFF: &str = "Este arquivo não foi alterado no PR.";
pub const PEEK_NO_TEXT: &str = "Sem diff em texto para este arquivo.";

pub fn unsupported_image_format(format: &str) -> String {
    format!("Formato de imagem não suportado ({format})")
}

pub fn image_io_failed(error: &str) -> String {
    format!("Não consegui guardar a imagem: {error}")
}

pub fn zoom_percent(zoom: u16) -> String {
    format!("{zoom}%")
}

pub fn summary_project_part(repo: &str) -> String {
    format!("O projeto · {repo}")
}

pub fn summary_pr_part(number: Option<u64>) -> String {
    match number {
        Some(number) => format!("Este PR · #{number}"),
        None => "Este PR".to_owned(),
    }
}

pub fn summary_saved_note(date: &str) -> String {
    format!("visão salva de {date}")
}

pub fn plan_footer(agent: &str, model: &str, login: &str) -> String {
    format!("_Plano preparado com Agent Plan ({agent} · {model}) e revisado por @{login}._")
}

pub fn no_account(host: &str) -> String {
    format!("nenhuma conta do GitHub conectada em {host}")
}

pub fn publish_failed(error: &str) -> String {
    format!("Falha ao publicar o plano: {error}")
}

pub fn publish_unconfirmed(error: &str) -> String {
    format!(
        "Não consegui confirmar se o plano foi publicado ({error}); o rascunho ficou travado para não duplicar. Confira a issue no GitHub."
    )
}

pub fn published_not_recorded(error: &str) -> String {
    format!(
        "O comentário foi publicado, mas não consegui marcar o rascunho como publicado: {error}"
    )
}

pub fn plan_save_failed(error: &str) -> String {
    format!("Falha ao salvar o plano: {error}")
}

pub fn plan_update_failed(error: &str) -> String {
    format!("Falha ao atualizar o plano: {error}")
}

pub fn subject_property(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Review | SessionKind::Summary => PROPERTY_PR,
        SessionKind::Plan => PROPERTY_ISSUE,
    }
}

pub fn unknown_subject(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Review | SessionKind::Summary => UNKNOWN_PR,
        SessionKind::Plan => UNKNOWN_ISSUE,
    }
}

pub fn filter_label(filter: SessionFilter) -> &'static str {
    match filter {
        SessionFilter::All => "Todas as sessões",
        SessionFilter::Awaiting => "Aguardando você",
        SessionFilter::Running => "Rodando",
        SessionFilter::Completed => "Concluídas",
        SessionFilter::Archived => "Arquivadas",
    }
}

pub fn status_label(status: CardStatus) -> &'static str {
    match status {
        CardStatus::Running => "rodando",
        CardStatus::Awaiting => "aguardando você",
        CardStatus::Completed => "concluída",
        CardStatus::Failed => "erro",
        CardStatus::Archived => "arquivada",
    }
}

pub fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::High => "Alto",
        Severity::Medium => "Médio",
        Severity::Low => "Baixo",
    }
}

pub fn severity_short(severity: Severity) -> &'static str {
    match severity {
        Severity::High => "A",
        Severity::Medium => "M",
        Severity::Low => "B",
    }
}

pub fn permission_option(kind: &str, fallback: &str) -> String {
    match kind {
        "allow_once" => "Permitir uma vez".into(),
        "allow_always" => "Permitir nesta sessão".into(),
        "reject_once" => "Recusar".into(),
        "reject_always" => "Recusar sempre".into(),
        _ => fallback.into(),
    }
}

pub fn tool_kind(kind: &str) -> &'static str {
    match kind {
        "read" => "leitura",
        "edit" => "edição",
        "delete" => "exclusão",
        "move" => "mover",
        "search" => "busca",
        "execute" => "comando",
        "think" => "raciocínio",
        "fetch" => "rede",
        "switch_mode" => "modo",
        "subagent" => "subagente",
        _ => "ferramenta",
    }
}

pub fn tool_kind_count(kind: &str, count: usize) -> String {
    if count == 1 {
        return format!("1 {}", tool_kind(kind));
    }
    let plural = match kind {
        "read" => "leituras",
        "edit" => "edições",
        "delete" => "exclusões",
        "move" => "movimentações",
        "search" => "buscas",
        "execute" => "comandos",
        "think" => "raciocínios",
        "fetch" => "rede",
        "switch_mode" => "modos",
        "subagent" => "subagentes",
        _ => "ferramentas",
    };
    format!("{count} {plural}")
}

pub fn action_count(count: usize) -> String {
    match count {
        1 => "1 ação".into(),
        _ => format!("{count} ações"),
    }
}

fn thinking_duration(duration: std::time::Duration) -> Option<String> {
    let seconds = duration.as_secs();
    match seconds {
        0 => None,
        1..=59 => Some(format!("{seconds}s")),
        _ if seconds.is_multiple_of(60) => Some(format!("{}min", seconds / 60)),
        _ => Some(format!("{}min {}s", seconds / 60, seconds % 60)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubagentOutcome {
    Completed,
    Failed,
    Stopped,
}

fn clock(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn subagent_running(elapsed: Option<std::time::Duration>, steps: u32) -> String {
    let mut parts = Vec::new();
    if let Some(elapsed) = elapsed {
        parts.push(format!("rodando há {}", clock(elapsed)));
    }
    if steps > 0 {
        parts.push(action_count(steps as usize));
    }
    if parts.is_empty() {
        return "rodando".into();
    }
    parts.join(" · ")
}

pub fn subagent_finished(
    outcome: SubagentOutcome,
    elapsed: Option<std::time::Duration>,
    steps: u32,
) -> String {
    let mut parts = Vec::new();
    if let Some(duration) = elapsed.and_then(thinking_duration) {
        parts.push(duration);
    }
    if steps > 0 {
        parts.push(action_count(steps as usize));
    }
    parts.push(
        match outcome {
            SubagentOutcome::Completed => "concluído",
            SubagentOutcome::Failed => "falhou",
            SubagentOutcome::Stopped => "interrompido",
        }
        .into(),
    );
    parts.join(" · ")
}

pub fn verdict(event: ReviewEvent) -> &'static str {
    match event {
        ReviewEvent::Approve => VERDICT_APPROVE,
        ReviewEvent::RequestChanges => VERDICT_REQUEST_CHANGES,
        ReviewEvent::Comment => VERDICT_COMMENT,
    }
}

pub fn waiting_subagents(count: usize) -> String {
    match count {
        1 => "aguardando 1 subagente…".into(),
        _ => format!("aguardando {count} subagentes…"),
    }
}

pub const COLLAPSE_DOCK: &str = "Recolher";

pub fn collapse_dock_tooltip(shortcut: &str) -> String {
    format!("Recolher o dock ({shortcut})")
}

pub fn chat_pill_tooltip(shortcut: &str) -> String {
    format!("Mostrar ou recolher o chat ({shortcut})")
}

pub const DRAWER_EXPAND: &str = "Expandir";
pub const DRAWER_COLLAPSE: &str = "Recolher";
pub const SWITCH_SESSION: &str = "Trocar de sessão";

pub fn hosted_session(kind: &str, age: &str, status: CardStatus) -> String {
    format!("{kind} · {age} · {}", status_label(status))
}

pub fn chat_pill(status: CardStatus, running_subagents: usize) -> String {
    match running_subagents {
        0 => status_label(status).to_owned(),
        count => format!(
            "{} · {}",
            status_label(status),
            running_with_subagents(count)
        ),
    }
}

pub fn running_with_subagents(count: usize) -> String {
    match count {
        1 => "1 subagente".into(),
        _ => format!("{count} subagentes"),
    }
}

pub fn activity_summary(summary: &ActivitySummary) -> String {
    let thinking = summary.thinking.and_then(thinking_duration);
    if summary.actions == 0 {
        let times = match summary.thoughts {
            1 => "pensou 1 vez".to_owned(),
            count => format!("pensou {count} vezes"),
        };
        return match thinking {
            Some(duration) => format!("{times} · {duration}"),
            None => times,
        };
    }
    let kinds = summary
        .by_kind
        .iter()
        .map(|(kind, count)| tool_kind_count(kind, *count))
        .collect::<Vec<_>>()
        .join(", ");
    let mut label = format!("{} · {kinds}", action_count(summary.actions));
    if let Some(duration) = thinking {
        label.push_str(&format!(" · pensou {duration}"));
    }
    label
}

pub fn activity_failed(count: usize) -> String {
    match count {
        1 => " · 1 falhou".into(),
        _ => format!(" · {count} falharam"),
    }
}

pub fn activity_working(actions: usize) -> String {
    match actions {
        0 => "Trabalhando".into(),
        _ => format!("Trabalhando · {}", action_count(actions)),
    }
}

pub fn initial_prompt(chars: usize) -> String {
    let digits = chars.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    format!("{INITIAL_PROMPT} · {grouped} caracteres")
}

pub fn answered(label: &str) -> String {
    format!("Respondido: {label}")
}

pub fn thought_for(seconds: u64) -> String {
    format!("Pensou por {seconds}s")
}

pub fn interrupted(reason: &str) -> String {
    match reason {
        "cancelled" => "Turno interrompido por você".into(),
        "max_tokens" => "Turno encerrado: limite de tokens".into(),
        "max_turn_requests" => "Turno encerrado: limite de passos".into(),
        "refusal" => "O agente recusou continuar".into(),
        other => format!("Turno encerrado ({other})"),
    }
}

pub fn skipped_outside(count: usize) -> String {
    match count {
        1 => "1 achado descartado (fora dos arquivos do PR)".into(),
        _ => format!("{count} achados descartados (fora dos arquivos do PR)"),
    }
}

pub fn skipped_unreadable(count: usize) -> String {
    match count {
        1 => "1 achado descartado (formato ilegível)".into(),
        _ => format!("{count} achados descartados (formato ilegível)"),
    }
}

pub fn pr_heading(pr: &PrRef) -> String {
    format!("{} #{}", pr.repo, pr.number)
}

pub fn draft_created_in(pr: &PrRef) -> String {
    format!("Rascunho criado em {}#{}", pr.repo, pr.number)
}

pub fn unknown_finding_target(pr: &PrRef) -> String {
    format!(
        "{}#{} não faz parte desta sessão; o rascunho não foi criado",
        pr.repo, pr.number
    )
}

pub fn findings_heading(count: usize) -> String {
    match count {
        1 => "1 achado".into(),
        _ => format!("{count} achados"),
    }
}

pub fn archived_more(count: usize) -> String {
    match count {
        1 => "+1 sessão arquivada".into(),
        _ => format!("+{count} sessões arquivadas"),
    }
}

pub fn status_bar(running: usize, awaiting: usize) -> String {
    let agents = match running {
        1 => "1 agente rodando".to_owned(),
        _ => format!("{running} agentes rodando"),
    };
    format!("{agents} · {awaiting} aguardando você")
}

pub fn action_failed(error: &str) -> String {
    format!("Falhou: {error}")
}

pub fn location(path: &str, line: u32) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    format!("{file}:{line}")
}

pub fn reference(path: &str, line: u32) -> String {
    format!("@{path}:{line} ")
}

pub fn more_files(count: usize) -> String {
    match count {
        1 => "+1 arquivo".into(),
        _ => format!("+{count} arquivos"),
    }
}

pub fn subject_counts(files: u32) -> String {
    match files {
        1 => "1 arquivo".to_owned(),
        _ => format!("{files} arquivos"),
    }
}

pub fn peek_location(path: &str, line: Option<u32>) -> String {
    match line {
        Some(line) => format!("{path}:{line}"),
        None => path.to_owned(),
    }
}

pub fn worktree_invalid(error: &str) -> String {
    format!("worktree inválido: {error}")
}

pub fn unknown_transport(transport: &str) -> String {
    format!("transporte desconhecido nesta sessão: {transport}")
}

pub fn transport_unavailable(transport: &str) -> String {
    format!("este agente não roda mais pelo transporte `{transport}`")
}

pub fn resume_failed(error: &str) -> String {
    format!("Não consegui retomar: {error}")
}

pub fn blocked_image(alt: &str, url: &str) -> String {
    let alt = if alt.is_empty() {
        "sem descrição"
    } else {
        alt
    };
    format!("_imagem bloqueada: {alt}_ (`{url}`)")
}

pub fn blocked_link(url: &str) -> String {
    format!("Link bloqueado (só http/https): {url}")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn hosted_session_joins_kind_age_and_status() {
        assert_eq!(
            hosted_session("Review", "há 5 min", CardStatus::Running),
            "Review · há 5 min · rodando"
        );
    }

    #[test]
    fn subject_counts_count_the_changed_files() {
        assert_eq!(subject_counts(1), "1 arquivo");
        assert_eq!(subject_counts(12), "12 arquivos");
    }

    #[test]
    fn more_files_and_peek_location_read_naturally() {
        assert_eq!(more_files(1), "+1 arquivo");
        assert_eq!(more_files(7), "+7 arquivos");
        assert_eq!(peek_location("src/a.rs", Some(12)), "src/a.rs:12");
        assert_eq!(peek_location("src/a.rs", None), "src/a.rs");
    }

    #[test]
    fn verdicts_have_their_chip_labels() {
        assert_eq!(verdict(ReviewEvent::Approve), "Approve");
        assert_eq!(verdict(ReviewEvent::RequestChanges), "Request changes");
        assert_eq!(verdict(ReviewEvent::Comment), "Comment");
    }

    fn summary(
        by_kind: &[(&str, usize)],
        failed: usize,
        thinking: Option<u64>,
        thoughts: usize,
    ) -> ActivitySummary {
        ActivitySummary {
            actions: by_kind.iter().map(|(_, count)| count).sum(),
            by_kind: by_kind
                .iter()
                .map(|(kind, count)| ((*kind).to_owned(), *count))
                .collect(),
            failed,
            thinking: thinking.map(Duration::from_secs),
            thoughts,
        }
    }

    #[test]
    fn kinds_use_singular_and_plural_forms() {
        assert_eq!(tool_kind_count("execute", 1), "1 comando");
        assert_eq!(tool_kind_count("execute", 5), "5 comandos");
        assert_eq!(tool_kind_count("read", 3), "3 leituras");
        assert_eq!(tool_kind_count("edit", 2), "2 edições");
        assert_eq!(tool_kind_count("search", 1), "1 busca");
        assert_eq!(tool_kind_count("delete", 2), "2 exclusões");
        assert_eq!(tool_kind_count("fetch", 2), "2 rede");
        assert_eq!(tool_kind_count("think", 2), "2 raciocínios");
        assert_eq!(tool_kind_count("move", 2), "2 movimentações");
        assert_eq!(tool_kind_count("switch_mode", 2), "2 modos");
        assert_eq!(tool_kind_count("subagent", 1), "1 subagente");
        assert_eq!(tool_kind_count("subagent", 3), "3 subagentes");
        assert_eq!(tool_kind("subagent"), "subagente");
        assert_eq!(tool_kind_count("other", 2), "2 ferramentas");
        assert_eq!(tool_kind_count("other", 1), "1 ferramenta");
    }

    #[test]
    fn running_subagent_shows_clock_and_actions() {
        let secs = |seconds| Some(Duration::from_secs(seconds));
        assert_eq!(subagent_running(secs(48), 12), "rodando há 0:48 · 12 ações");
        assert_eq!(subagent_running(secs(125), 1), "rodando há 2:05 · 1 ação");
        assert_eq!(subagent_running(secs(3600), 0), "rodando há 60:00");
        assert_eq!(subagent_running(None, 3), "3 ações");
        assert_eq!(subagent_running(None, 0), "rodando");
    }

    #[test]
    fn finished_subagent_shows_duration_actions_and_outcome() {
        let secs = |seconds| Some(Duration::from_secs(seconds));
        assert_eq!(
            subagent_finished(SubagentOutcome::Completed, secs(95), 12),
            "1min 35s · 12 ações · concluído"
        );
        assert_eq!(
            subagent_finished(SubagentOutcome::Failed, secs(7), 1),
            "7s · 1 ação · falhou"
        );
        assert_eq!(
            subagent_finished(SubagentOutcome::Stopped, None, 0),
            "interrompido"
        );
        assert_eq!(
            subagent_finished(SubagentOutcome::Completed, Some(Duration::ZERO), 2),
            "2 ações · concluído"
        );
    }

    #[test]
    fn subagent_counts_use_singular_and_plural() {
        assert_eq!(waiting_subagents(1), "aguardando 1 subagente…");
        assert_eq!(waiting_subagents(3), "aguardando 3 subagentes…");
        assert_eq!(running_with_subagents(1), "1 subagente");
        assert_eq!(running_with_subagents(3), "3 subagentes");
    }

    #[test]
    fn finished_summary_lists_actions_and_kinds() {
        let summary = summary(&[("execute", 5), ("read", 3), ("search", 1)], 0, None, 0);
        assert_eq!(
            activity_summary(&summary),
            "9 ações · 5 comandos, 3 leituras, 1 busca"
        );
    }

    #[test]
    fn single_action_is_singular() {
        assert_eq!(
            activity_summary(&summary(&[("read", 1)], 0, None, 0)),
            "1 ação · 1 leitura"
        );
    }

    #[test]
    fn thinking_time_shows_from_one_second() {
        let kinds = [("read", 2)];
        assert_eq!(
            activity_summary(&summary(&kinds, 0, Some(48), 2)),
            "2 ações · 2 leituras · pensou 48s"
        );
        assert_eq!(
            activity_summary(&summary(&kinds, 0, Some(0), 2)),
            "2 ações · 2 leituras"
        );
        assert_eq!(
            activity_summary(&summary(&kinds, 0, Some(125), 2)),
            "2 ações · 2 leituras · pensou 2min 5s"
        );
        assert_eq!(
            activity_summary(&summary(&kinds, 0, Some(120), 2)),
            "2 ações · 2 leituras · pensou 2min"
        );
    }

    #[test]
    fn thoughts_only_runs_read_as_thinking() {
        assert_eq!(
            activity_summary(&summary(&[], 0, None, 3)),
            "pensou 3 vezes"
        );
        assert_eq!(activity_summary(&summary(&[], 0, None, 1)), "pensou 1 vez");
        assert_eq!(
            activity_summary(&summary(&[], 0, Some(48), 3)),
            "pensou 3 vezes · 48s"
        );
    }

    #[test]
    fn failures_have_their_own_label() {
        assert_eq!(activity_failed(1), " · 1 falhou");
        assert_eq!(activity_failed(3), " · 3 falharam");
    }

    #[test]
    fn working_label_counts_actions() {
        assert_eq!(activity_working(0), "Trabalhando");
        assert_eq!(activity_working(1), "Trabalhando · 1 ação");
        assert_eq!(activity_working(9), "Trabalhando · 9 ações");
    }

    #[test]
    fn initial_prompt_groups_thousands_with_dots() {
        assert_eq!(initial_prompt(481), "Prompt inicial · 481 caracteres");
        assert_eq!(initial_prompt(1840), "Prompt inicial · 1.840 caracteres");
        assert_eq!(
            initial_prompt(1_234_567),
            "Prompt inicial · 1.234.567 caracteres"
        );
        assert_eq!(
            initial_prompt(100_000),
            "Prompt inicial · 100.000 caracteres"
        );
    }
}
