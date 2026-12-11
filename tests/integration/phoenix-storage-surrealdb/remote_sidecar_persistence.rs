use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use phoenix_storage_surrealdb::memory_substrate::{MemorySubstrate, RememberRequest};
use phoenix_storage_surrealdb::{
    SurrealConfig, SurrealEndpoint, SurrealRepositories, LOCAL_OWNER_SCOPE,
};

struct SurrealGuard(Child);

impl Drop for SurrealGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/PID", &self.0.id().to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x08000000)
                .status();
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn find_surreal_executable() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PHOENIX_SURREAL_EXE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(path);
    }
    if let Some(path) = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(if cfg!(windows) { "surreal.exe" } else { "surreal" }))
            .find(|path| path.is_file())
    }) {
        return Some(path);
    }
    [
        std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("SurrealDB/surreal.exe")),
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("SurrealDB/surreal.exe")),
    ]
    .into_iter()
    .flatten()
    .find(|path| path.is_file())
}

fn reserve_loopback_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn spawn_surreal_server(exe: &Path, data_dir: &Path) -> (SurrealGuard, String) {
    let port = reserve_loopback_port();
    let bind = format!("127.0.0.1:{port}");
    let url = format!("ws://{bind}");
    let mut cmd = Command::new(exe);
    cmd.arg("db")
        .arg("start")
        .env("SURREAL_BIND", &bind)
        .env(
            "SURREAL_PATH",
            format!("surrealkv://{}", data_dir.to_string_lossy().replace('\\', "/")),
        )
        .env("SURREAL_UNAUTHENTICATED", "true")
        .env("SURREAL_LOG", "warn")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.spawn().expect("spawn surreal db start");
    let addr: SocketAddr = bind.parse().expect("parse loopback socket");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            panic!("surreal exited early with {status}");
        }
        if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("surreal did not bind {bind} within 30s");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    (SurrealGuard(child), url)
}

#[test]
#[ignore = "requires installed surreal binary"]
fn remote_loopback_surreal_persists_across_server_restart() {
    let exe = find_surreal_executable().expect("installed surreal binary must be present");
    let temp = tempfile::Builder::new()
        .prefix("phoenix-surreal-smoke-")
        .tempdir()
        .expect("create temp dir");
    let data_dir = temp.path().join("store");
    std::fs::create_dir_all(&data_dir).expect("create data dir");

    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build tokio runtime");
            rt.block_on(async move {
                let (guard1, url1) = spawn_surreal_server(&exe, &data_dir);
                let cfg1 = SurrealConfig {
                    endpoint: SurrealEndpoint::Remote { url: url1 },
                    namespace: "phoenix_smoke".into(),
                    database: "smoke_db".into(),
                    username: None,
                    password: None,
                    tuning: Default::default(),
                };
                let repos1 = SurrealRepositories::open(&cfg1, LOCAL_OWNER_SCOPE)
                    .await
                    .expect("open phase 1 repositories");
                let substrate1 = MemorySubstrate::new(repos1.engine.clone());
                substrate1
                    .apply_schema()
                    .await
                    .expect("apply substrate schema");

                let req = RememberRequest::new(
                    LOCAL_OWNER_SCOPE,
                    "phoenix-remote-sidecar-persistence-marker",
                );
                let id = substrate1.remember(&req).await.expect("write record");
                let read1 = substrate1
                    .get(LOCAL_OWNER_SCOPE, &id)
                    .await
                    .expect("read record phase 1")
                    .expect("record must exist in phase 1");
                assert_eq!(read1.content, "phoenix-remote-sidecar-persistence-marker");

                repos1.engine.shutdown().await.expect("shutdown phase 1 engine");
                drop(repos1);
                drop(guard1);

                let (_guard2, url2) = spawn_surreal_server(&exe, &data_dir);
                let cfg2 = SurrealConfig {
                    endpoint: SurrealEndpoint::Remote { url: url2 },
                    namespace: "phoenix_smoke".into(),
                    database: "smoke_db".into(),
                    username: None,
                    password: None,
                    tuning: Default::default(),
                };
                let repos2 = SurrealRepositories::open(&cfg2, LOCAL_OWNER_SCOPE)
                    .await
                    .expect("open phase 2 repositories");
                let substrate2 = MemorySubstrate::new(repos2.engine.clone());
                let read2 = substrate2
                    .get(LOCAL_OWNER_SCOPE, &id)
                    .await
                    .expect("read record phase 2")
                    .expect("record must persist across surreal restart");
                assert_eq!(read2.content, "phoenix-remote-sidecar-persistence-marker");
                repos2.engine.shutdown().await.expect("shutdown phase 2 engine");
            });
        })
        .expect("spawn test thread")
        .join()
        .expect("test thread panicked");
}
