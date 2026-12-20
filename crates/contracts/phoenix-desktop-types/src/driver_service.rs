//! The shared service handle a driver plugin registers for the control
//! session.

use std::sync::Arc;

use crate::accessibility::Accessibility;
use crate::driver::Driver;

/// Driver and accessibility handle registered by the native driver plugin.
///
/// The control session resolves this service from the plugin context and calls
/// the driver for observation, input and the takeover stream. It lives in the
/// contracts crate so the registering and the consuming plugin share one type
/// without depending on each other.
#[derive(Clone)]
pub struct DriverService {
    driver: Arc<dyn Driver>,
    accessibility: Arc<dyn Accessibility>,
}

impl DriverService {
    /// Build the service from a driver and an accessibility backend.
    #[must_use]
    pub fn new(driver: Arc<dyn Driver>, accessibility: Arc<dyn Accessibility>) -> Self {
        Self {
            driver,
            accessibility,
        }
    }

    /// The desktop driver.
    #[must_use]
    pub fn driver(&self) -> Arc<dyn Driver> {
        Arc::clone(&self.driver)
    }

    /// The accessibility backend.
    #[must_use]
    pub fn accessibility(&self) -> Arc<dyn Accessibility> {
        Arc::clone(&self.accessibility)
    }
}

impl std::fmt::Debug for DriverService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DriverService")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::accessibility::Accessibility;
    use crate::driver::Driver;
    use crate::testing::{FakeAccessibility, FakeDriver};

    use super::DriverService;

    #[test]
    fn the_service_exposes_the_backends_it_was_built_with() {
        let driver: Arc<dyn Driver> = Arc::new(FakeDriver::new());
        let accessibility: Arc<dyn Accessibility> = Arc::new(FakeAccessibility::new());
        let service = DriverService::new(Arc::clone(&driver), Arc::clone(&accessibility));

        assert!(Arc::ptr_eq(&service.driver(), &driver));
        assert!(Arc::ptr_eq(&service.accessibility(), &accessibility));
        assert!(format!("{service:?}").contains("DriverService"));
    }
}
