pub mod graph;
pub mod invariants;
pub mod adaptive;
pub mod gate;
pub mod progress;
pub mod replan;
pub mod state_machine;
pub use graph::*;
pub use invariants::*;
pub use adaptive::*;
pub use gate::*;
pub use progress::*;
pub use replan::*;
pub use state_machine::*;
use forge_domain::{Task, TaskGraph, TaskStatus};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

pub type BoxFuture = Pin<Box<dyn Future<Output = TaskStatus> + Send>>;

pub trait TaskExecutor: Send + Sync {
    fn execute(&self, task: Task) -> BoxFuture;
}

/// Adapter for an async closure `Fn(Task) -> Future<Output = TaskStatus>`.
pub struct AsyncFnExecutor<F>(pub F);

impl<F, Fut> TaskExecutor for AsyncFnExecutor<F>
where
    F: Fn(Task) -> Fut + Send + Sync,
    Fut: Future<Output = TaskStatus> + Send + 'static,
{
    fn execute(&self, task: Task) -> BoxFuture {
        Box::pin((self.0)(task))
    }
}

pub enum SchedulerCommand {
    Submit {
        graph: TaskGraph,
        config: SchedulerConfig,
        executor: Arc<dyn TaskExecutor>,
        reply: oneshot::Sender<Result<TaskGraph, String>>,
    },
    Shutdown,
}

#[derive(Clone)]
pub struct SchedulerHandle {
    tx: mpsc::Sender<SchedulerCommand>,
}

impl SchedulerHandle {
    pub fn spawn() -> (Self, SchedulerActor) {
        let (tx, rx) = mpsc::channel(64);
        (Self { tx }, SchedulerActor { rx, children: JoinSet::new() })
    }

    pub async fn submit(
        &self,
        graph: TaskGraph,
        config: SchedulerConfig,
        executor: Arc<dyn TaskExecutor>,
    ) -> Result<TaskGraph, String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(SchedulerCommand::Submit { graph, config, executor, reply })
            .await
            .map_err(|_| "scheduler stopped".to_string())?;
        rx.await.map_err(|_| "scheduler dropped request".to_string())?
    }

    pub async fn shutdown(&self) {
        let _ = self.tx.send(SchedulerCommand::Shutdown).await;
    }
}

/// Owns the scheduler mailbox and a JoinSet of long-running graph executions.
/// The actor never awaits an agent directly; each submitted graph runs in a child task.
pub struct SchedulerActor {
    rx: mpsc::Receiver<SchedulerCommand>,
    children: JoinSet<()>,
}

impl SchedulerActor {
    pub async fn run(mut self) {
        loop {
            tokio::select! {
                command = self.rx.recv() => {
                    match command {
                        Some(SchedulerCommand::Submit { graph, config, executor, reply }) => {
                            self.children.spawn(async move {
                                let runner = move |task: Task| {
                                    let executor = executor.clone();
                                    async move { executor.execute(task).await }
                                };
                                let result = crate::graph::run_graph(graph, config, runner).await;
                                let _ = reply.send(Ok(result));
                            });
                        }
                        Some(SchedulerCommand::Shutdown) | None => break,
                    }
                }
                Some(_) = self.children.join_next(), if !self.children.is_empty() => {
                    // completed child tasks are reaped; the actor remains responsive
                }
            }
        }
        // Let in-flight graphs observe shutdown and drain.
        while self.children.join_next().await.is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_domain::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn task(id: &str) -> Task {
        Task {
            id: TaskId::from(id),
            run_id: RunId::from("r"),
            objective: id.into(),
            kind: TaskKind::Implement,
            status: TaskStatus::Pending,
            dependencies: vec![],
            profile: "worker".into(),
            skills: vec![],
            scope: FileScope::default(),
            isolation: "shared".into(),
            risk: RiskLevel::Low,
            acceptance: vec![],
            resources: vec![],
            revision: 0,
        }
    }

    #[tokio::test]
    async fn actor_accepts_commands_while_tasks_run_in_children() {
        let (handle, actor) = SchedulerHandle::spawn();
        let actor_task = tokio::spawn(actor.run());
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let a = active.clone();
        let m = max_active.clone();
        let executor: Arc<dyn TaskExecutor> = Arc::new(AsyncFnExecutor(move |_task: Task| {
            let active = a.clone();
            let max_active = m.clone();
            async move {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_active.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(30)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                TaskStatus::Succeeded
            }
        }));
        let mut graph = TaskGraph::new();
        graph.add_task(task("a")).unwrap();
        graph.add_task(task("b")).unwrap();
        let config = SchedulerConfig { max_concurrent: 2, resources: Default::default() };
        let (r1, r2) = tokio::join!(
            handle.submit(graph.clone(), SchedulerConfig { max_concurrent: 2, resources: Default::default() }, executor.clone()),
            handle.submit(graph, config, executor),
        );
        let g1 = r1.unwrap();
        let g2 = r2.unwrap();
        assert!(g1.tasks.values().all(|t| t.status == TaskStatus::Succeeded));
        assert!(g2.tasks.values().all(|t| t.status == TaskStatus::Succeeded));
        assert_eq!(max_active.load(Ordering::SeqCst), 4);
        handle.shutdown().await;
        actor_task.await.unwrap();
    }
}
