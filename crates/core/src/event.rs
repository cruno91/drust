use std::sync::Arc;

use async_trait::async_trait;

use crate::Result;

/// Reacts to an event, and may change it.
#[async_trait]
pub trait EventListener<E: Send>: Send + Sync {
    async fn handle(&self, event: &mut E) -> Result<()>;
}

/// The listeners for one type of event.
pub struct Dispatcher<E> {
    listeners: Vec<(i32, Arc<dyn EventListener<E>>)>,
}

impl<E> Default for Dispatcher<E> {
    fn default() -> Self {
        Self {
            listeners: Vec::new(),
        }
    }
}

impl<E: Send> Dispatcher<E> {
    /// Lower weights run first. Equal weights run in the order they were added.
    pub fn listen(&mut self, weight: i32, listener: Arc<dyn EventListener<E>>) {
        let position = self
            .listeners
            .partition_point(|(other, _)| *other <= weight);
        self.listeners.insert(position, (weight, listener));
    }

    /// Runs the listeners in order, stopping at the first error.
    pub async fn dispatch(&self, event: &mut E) -> Result<()> {
        for (_, listener) in &self.listeners {
            listener.handle(event).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    struct Presave(Vec<&'static str>);

    struct Append(&'static str);

    #[async_trait]
    impl EventListener<Presave> for Append {
        async fn handle(&self, event: &mut Presave) -> Result<()> {
            event.0.push(self.0);
            Ok(())
        }
    }

    struct Reject;

    #[async_trait]
    impl EventListener<Presave> for Reject {
        async fn handle(&self, _: &mut Presave) -> Result<()> {
            Err(Error::Listener("rejected".into()))
        }
    }

    #[tokio::test]
    async fn listeners_run_by_weight_then_insertion_order() {
        let mut dispatcher = Dispatcher::default();
        dispatcher.listen(10, Arc::new(Append("last")));
        dispatcher.listen(0, Arc::new(Append("first")));
        dispatcher.listen(0, Arc::new(Append("second")));
        let mut event = Presave(vec![]);
        dispatcher.dispatch(&mut event).await.unwrap();
        assert_eq!(event.0, ["first", "second", "last"]);
    }

    #[tokio::test]
    async fn an_error_stops_later_listeners() {
        let mut dispatcher = Dispatcher::default();
        dispatcher.listen(0, Arc::new(Reject));
        dispatcher.listen(1, Arc::new(Append("never")));
        let mut event = Presave(vec![]);
        assert!(dispatcher.dispatch(&mut event).await.is_err());
        assert!(event.0.is_empty());
    }
}
