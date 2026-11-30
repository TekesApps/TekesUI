//! Regression test proving concurrent macOS worker spawns never inherit parent non-CLOEXEC
//! descriptors and that SIGKILL transitions killed workers to `Failed` while siblings survive.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    use anyhow::{Result, bail, ensure};
    use serde_json::{Value, json};
    use std::ffi::c_int;
    use std::os::unix::{fs::MetadataExt, io::AsRawFd, net::UnixStream};
    use std::time::{Duration, Instant};
    use tekes_ui_module_runtime::component::{Capabilities, Output, RequestBody};
    use tekes_ui_module_runtime::{
        ComponentDefinition, ComponentEmitter, ProcessComponent, ProcessComponentOptions,
        ProcessModule, ProcessStatus, run_component_worker_from_args,
    };

    const F_GETFD: c_int = 1;
    const F_SETFD: c_int = 2;
    unsafe extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        fn kill(pid: c_int, sig: c_int) -> c_int;
    }

    struct FdProbeWorker;
    impl ProcessModule for FdProbeWorker {
        fn handle(&mut self, req: RequestBody, _: &ComponentEmitter) -> Result<Value> {
            let RequestBody::Message { topic, payload } = req else {
                bail!("unsupported request")
            };
            match topic.as_str() {
                "fds" => {
                    let mut extra_sockets = Vec::new();
                    for entry in std::fs::read_dir("/dev/fd")? {
                        let entry = entry?;
                        let fd: i32 = entry.file_name().to_string_lossy().parse().unwrap_or(-1);
                        let mode = entry.metadata()?.mode();
                        if (mode & 0o170000) == 0o140000 && fd > 4 {
                            extra_sockets.push(fd);
                        }
                    }
                    Ok(json!({ "pid": std::process::id(), "extra_sockets": extra_sockets }))
                }
                "ping" => Ok(json!({ "pong": payload, "pid": std::process::id() })),
                other => bail!("unknown topic: {other}"),
            }
        }
    }

    let args = std::env::args().collect::<Vec<_>>();
    let defs = [ComponentDefinition {
        id: "spawn-fd-probe",
        capabilities: Capabilities::HEADLESS,
        create: || Box::new(FdProbeWorker),
    }];
    if run_component_worker_from_args(&defs, &args)? {
        return Ok(());
    }

    // Deliberately hold an inheritable (non-FD_CLOEXEC) UNIX socket pair in the host process
    // while spawning 10 concurrent workers to verify POSIX_SPAWN_CLOEXEC_DEFAULT + SPAWN_LOCK
    // prevent descriptor inheritance across siblings and external descriptors alike.
    let (leaked_a, leaked_b) = UnixStream::pair()?;
    for fd in [leaked_a.as_raw_fd(), leaked_b.as_raw_fd()] {
        // SAFETY: `fd` is an open owned descriptor in this process.
        unsafe {
            let flags = fcntl(fd, F_GETFD, 0);
            ensure!(flags >= 0, "F_GETFD failed on {fd}");
            ensure!(
                fcntl(fd, F_SETFD, flags & !1) == 0,
                "clear FD_CLOEXEC failed"
            );
        }
    }

    let procs: Vec<_> = (0..10)
        .map(|i| {
            ProcessComponent::spawn(
                ProcessComponentOptions::new("spawn-fd-probe", 900 + i as u64),
                || {},
            )
        })
        .collect::<Result<Vec<_>>>()?;

    let start_deadline = Instant::now() + Duration::from_secs(10);
    let mut pids = Vec::with_capacity(procs.len());
    for (idx, proc_handle) in procs.iter().enumerate() {
        while !matches!(proc_handle.status(), ProcessStatus::Ready { .. }) {
            ensure!(
                Instant::now() < start_deadline,
                "worker {idx} timed out reaching Ready: {:?}",
                proc_handle.status()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let req = proc_handle.request(RequestBody::Message {
            topic: "fds".into(),
            payload: Value::Null,
        })?;
        let resp = loop {
            let mut found = None;
            for ev in proc_handle.drain_events() {
                if let Output::Response { request, result } = ev.output
                    && request == req
                {
                    found = Some(result.map_err(anyhow::Error::msg)?);
                }
            }
            if let Some(value) = found {
                break value;
            }
            ensure!(
                Instant::now() < start_deadline,
                "worker {idx} timed out answering fds"
            );
            std::thread::sleep(Duration::from_millis(2));
        };
        let extra = resp["extra_sockets"]
            .as_array()
            .expect("extra_sockets array");
        ensure!(
            extra.is_empty(),
            "worker {idx} (pid {}) inherited extra socket fds: {extra:?}",
            resp["pid"]
        );
        pids.push(resp["pid"].as_u64().expect("worker pid") as c_int);
    }

    // SIGKILL workers 0..5 while 5..10 stay alive; every killed worker must reach Failed < 2s.
    for &pid in &pids[..5] {
        // SAFETY: sending SIGKILL to our freshly spawned worker PID.
        ensure!(unsafe { kill(pid, 9) } == 0, "SIGKILL failed for {pid}");
    }
    let kill_deadline = Instant::now() + Duration::from_secs(2);
    for (idx, proc_handle) in procs[..5].iter().enumerate() {
        while !matches!(proc_handle.status(), ProcessStatus::Failed { .. }) {
            ensure!(
                Instant::now() < kill_deadline,
                "killed worker {idx} (pid {}) stuck in {:?} with live siblings",
                pids[idx],
                proc_handle.status()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    // Surviving siblings 5..10 must stay Ready and answer requests cleanly.
    for (idx, proc_handle) in procs[5..].iter().enumerate() {
        let req = proc_handle.request(RequestBody::Message {
            topic: "ping".into(),
            payload: json!(idx),
        })?;
        let ping_deadline = Instant::now() + Duration::from_secs(5);
        let resp = loop {
            let mut found = None;
            for ev in proc_handle.drain_events() {
                if let Output::Response { request, result } = ev.output
                    && request == req
                {
                    found = Some(result.map_err(anyhow::Error::msg)?);
                }
            }
            if let Some(value) = found {
                break value;
            }
            ensure!(
                Instant::now() < ping_deadline,
                "surviving sibling {} failed to respond",
                idx + 5
            );
            std::thread::sleep(Duration::from_millis(2));
        };
        ensure!(resp["pong"] == json!(idx));
    }

    drop((leaked_a, leaked_b));
    println!(
        "SPAWN_FD_ISOLATION_OK spawned={} killed_failed=5 survivors_alive=5",
        procs.len()
    );
    Ok(())
}
