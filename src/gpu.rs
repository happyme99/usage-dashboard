use nvml_wrapper::{enum_wrappers::device::TemperatureSensor, Nvml};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

pub fn worker() -> io::Result<()> {
    let nvml = Nvml::init();
    let mut users = HashMap::new();
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let fields: Vec<_> = line.split(':').collect();
            if fields.len() >= 3 {
                if let Ok(uid) = fields[2].parse::<u32>() {
                    users.insert(uid, fields[0].to_string());
                }
            }
        }
    }
    for request in io::stdin().lock().lines() {
        request?;
        let result = match &nvml {
            Ok(nvml) => query(nvml, &users).map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let value = match result {
            Ok(data) => json!({"gpu": data, "gpu_error": null}),
            Err(error) => json!({"gpu": null, "gpu_error": format!("NVML: {error}")}),
        };
        serde_json::to_writer(io::stdout().lock(), &value)?;
        println!();
        io::stdout().flush()?;
    }
    Ok(())
}
fn query(
    nvml: &Nvml,
    names: &HashMap<u32, String>,
) -> Result<Value, nvml_wrapper::error::NvmlError> {
    let mut gpus = Vec::new();
    for index in 0..nvml.device_count()? {
        let device = nvml.device_by_index(index)?;
        let memory = device.memory_info().ok();
        let compute = device
            .running_compute_processes()
            .or_else(|_| device.running_compute_processes_v2());
        let graphics = device
            .running_graphics_processes()
            .or_else(|_| device.running_graphics_processes_v2());
        let available = compute.is_ok() || graphics.is_ok();
        let pids: HashSet<_> = compute
            .unwrap_or_default()
            .into_iter()
            .chain(graphics.unwrap_or_default())
            .map(|p| p.pid)
            .collect();
        let mut users = BTreeMap::<String, u64>::new();
        for pid in pids {
            let username = fs::read_to_string(format!("/proc/{pid}/status"))
                .ok()
                .and_then(|status| {
                    let uid = status
                        .lines()
                        .find(|line| line.starts_with("Uid:"))?
                        .split_whitespace()
                        .nth(1)?
                        .parse::<u32>()
                        .ok()?;
                    Some(names.get(&uid).cloned().unwrap_or_else(|| uid.to_string()))
                })
                .unwrap_or_else(|| "?".into());
            *users.entry(username).or_default() += 1;
        }
        gpus.push(json!({
            "index":index, "uuid":device.uuid().ok(), "name":device.name().unwrap_or_else(|_| "NVIDIA GPU".into()),
            "temperature.gpu":device.temperature(TemperatureSensor::Gpu).ok(),
            "fan.speed":device.fan_speed(0).ok(), "utilization.gpu":device.utilization_rates().ok().map(|r|r.gpu),
            "utilization.enc":device.encoder_utilization().ok().map(|r|r.utilization),
            "utilization.dec":device.decoder_utilization().ok().map(|r|r.utilization),
            "power.draw":device.power_usage().ok().map(|p|p/1000),
            "enforced.power.limit":device.enforced_power_limit().ok().map(|p|p/1000),
            "memory.used":memory.as_ref().map(|m|m.used/1048576), "memory.total":memory.as_ref().map(|m|m.total/1048576),
            "users":if available { serde_json::to_value(users).ok() } else { None },
        }));
    }
    Ok(json!({
        "hostname":fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim(),
        "driver_version":nvml.sys_driver_version().ok(), "query_time":chrono::Utc::now().to_rfc3339(), "gpus":gpus
    }))
}

// Keep NVML in a persistent child so driver hangs can still be terminated after six seconds.
pub struct GpuWorker {
    child: Child,
    input: ChildStdin,
    responses: Receiver<Value>,
}
impl GpuWorker {
    pub fn start() -> io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--gpu-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        let output = child.stdout.take().expect("piped stdout");
        let (tx, responses) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else {
                    break;
                };
                let Ok(value) = serde_json::from_str(&line) else {
                    break;
                };
                if tx.send(value).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            responses,
        })
    }
    pub fn sample(&mut self) -> Result<Value, String> {
        self.input
            .write_all(b"sample\n")
            .map_err(|e| e.to_string())?;
        self.input.flush().map_err(|e| e.to_string())?;
        self.responses
            .recv_timeout(Duration::from_secs(6))
            .map_err(|e| format!("GPU query failed: {e}"))
    }
}
impl Drop for GpuWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
