//! System stats for Home's System widget (CPU, memory, apps asleep)

use super::*;

#[derive(Debug, Clone, Default)]
pub struct SysStats {
    pub cpu_pct: f32,
    pub mem_used_pct: f32,
    pub mem_total_gb: f32,
    pub mem_avail_gb: f32,
    pub uptime: Duration,
    pub load1: f32,
    prev_cpu: Option<(u64, u64)>,
}

impl SysStats {
    pub fn refresh(&mut self) {
        if let Ok(stat) = std::fs::read_to_string("/proc/stat")
            && let Some(line) = stat.lines().next()
        {
            let vals: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            if vals.len() >= 5 {
                let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
                let total: u64 = vals.iter().sum();
                if let Some((pt, pi)) = self.prev_cpu {
                    let dt = total.saturating_sub(pt) as f32;
                    let di = idle.saturating_sub(pi) as f32;
                    if dt > 0.0 {
                        self.cpu_pct = ((1.0 - di / dt) * 100.0).clamp(0.0, 100.0);
                    }
                }
                self.prev_cpu = Some((total, idle));
            }
        }
        if let Ok(info) = std::fs::read_to_string("/proc/meminfo") {
            let field = |name: &str| -> f32 {
                info.lines()
                    .find(|l| l.starts_with(name))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|x| x.parse::<f32>().ok())
                    .unwrap_or(0.0)
            };
            let total = field("MemTotal:");
            let avail = field("MemAvailable:");
            if total > 0.0 {
                self.mem_total_gb = total / 1048576.0;
                self.mem_avail_gb = avail / 1048576.0;
                self.mem_used_pct = (1.0 - avail / total) * 100.0;
            }
        }
        if let Ok(up) = std::fs::read_to_string("/proc/uptime")
            && let Some(s) = up.split_whitespace().next().and_then(|x| x.parse::<f64>().ok())
        {
            self.uptime = Duration::from_secs_f64(s);
        }
        if let Ok(l) = std::fs::read_to_string("/proc/loadavg") {
            self.load1 = l.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
        }
    }
}

// ───────────────────────────── Canvas pieces ─────────────────────────────
