//! Command-line limits and child CPU selection.
use crate::Result;
use std::{env, fs, path::PathBuf};

pub struct Options {
    pub binary: PathBuf,
    pub objects: usize,
    pub samples: usize,
    pub cpu: Option<u32>,
}

impl Options {
    pub fn parse() -> Result<Option<Self>> {
        let mut args = env::args_os().skip(1);
        let mut binary = None;
        let mut objects = 1000;
        let mut samples = 15;
        let mut cpu = "auto".to_owned();
        while let Some(flag) = args.next() {
            if flag == "--help" {
                println!(
                    "resource-baseline --binary /absolute/personal-hub [--objects 1000] [--samples 15] [--cpu auto|none|NUMBER]"
                );
                return Ok(None);
            }
            let value = args.next().ok_or("missing_argument")?;
            match flag.to_str() {
                Some("--binary") => binary = Some(PathBuf::from(value)),
                Some("--objects") => {
                    objects = value
                        .to_str()
                        .ok_or("invalid_objects")?
                        .parse()
                        .map_err(|_| "invalid_objects")?
                }
                Some("--samples") => {
                    samples = value
                        .to_str()
                        .ok_or("invalid_samples")?
                        .parse()
                        .map_err(|_| "invalid_samples")?
                }
                Some("--cpu") => cpu = value.to_str().ok_or("invalid_cpu")?.into(),
                _ => return Err("unknown_argument"),
            }
        }
        if !(50..=10_000).contains(&objects) || !(1..=100).contains(&samples) {
            return Err("argument_out_of_range");
        }
        let path = binary.ok_or("binary_required")?;
        if !path.is_absolute() {
            return Err("absolute_binary_required");
        }
        let binary = path.canonicalize().map_err(|_| "binary_unavailable")?;
        if !binary.is_file() {
            return Err("binary_unavailable");
        }
        let status = fs::read_to_string("/proc/self/status").map_err(|_| "proc_unavailable")?;
        let allowed = status
            .lines()
            .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
            .ok_or("cpu_list_unavailable")?
            .trim();
        let mut cpus = Vec::new();
        for item in allowed.split(',') {
            let (first, last) = item.split_once('-').unwrap_or((item, item));
            let first: u32 = first.parse().map_err(|_| "invalid_cpu_list")?;
            let last: u32 = last.parse().map_err(|_| "invalid_cpu_list")?;
            cpus.extend(first..=last);
        }
        let cpu = match cpu.as_str() {
            "none" => None,
            "auto" => Some(*cpus.first().ok_or("empty_cpu_list")?),
            value => {
                let cpu = value.parse().map_err(|_| "invalid_cpu")?;
                if !cpus.contains(&cpu) {
                    return Err("cpu_not_allowed");
                }
                Some(cpu)
            }
        };
        Ok(Some(Self {
            binary,
            objects,
            samples,
            cpu,
        }))
    }
}
