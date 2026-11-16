use crate::shim::db::Pool;
use std::sync::Arc;

use super::{FileService, MessageService, ProjectService, SessionService};

#[derive(Clone)]
pub struct ServiceContext {
    pub pool: Arc<Pool>,
}

impl ServiceContext {
    pub fn new(pool: Pool) -> Self {
        Self {
            pool: Arc::new(pool),
        }
    }

    pub fn pool(&self) -> Pool {
        (*self.pool).clone()
    }
}

pub struct ServiceManager {
    context: ServiceContext,
    session_service: SessionService,
    message_service: MessageService,
    file_service: FileService,
    project_service: ProjectService,
}

impl ServiceManager {
    pub fn new(pool: Pool) -> Self {
        let context = ServiceContext::new(pool);

        Self {
            session_service: SessionService::new(context.clone()),
            message_service: MessageService::new(context.clone()),
            file_service: FileService::new(context.clone()),
            project_service: ProjectService::new(context.clone()),
            context,
        }
    }

    pub fn sessions(&self) -> &SessionService {
        &self.session_service
    }

    pub fn messages(&self) -> &MessageService {
        &self.message_service
    }

    pub fn files(&self) -> &FileService {
        &self.file_service
    }

    pub fn projects(&self) -> &ProjectService {
        &self.project_service
    }

    pub fn context(&self) -> &ServiceContext {
        &self.context
    }
}
