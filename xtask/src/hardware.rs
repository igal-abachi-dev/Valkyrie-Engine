//! What this PC is and how busy it is, asked of Windows and the graphics driver. Used by
//! `doctor` and by the benchmark records.

use crate::util::{self, Result};
use std::process::Command;

/// Runs one PowerShell expression and returns what it printed, trimmed.
pub fn powershell(expression: &str) -> Result<String> {
    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", expression]);
    Ok(util::output(&mut command, "check that PowerShell runs")?.trim().to_string())
}

/// One graphics card as Windows knows it.
pub struct Card {
    pub name: String,
    pub driver: String,
}

pub fn cards() -> Result<Vec<Card>> {
    let text =
        powershell("Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name + '|' + $_.DriverVersion }")?;
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(name, driver)| Card { name: name.trim().into(), driver: driver.trim().into() })
        .collect())
}

pub fn processor() -> Result<String> {
    powershell("(Get-CimInstance Win32_Processor | Select-Object -First 1).Name")
}

pub fn memory_gb() -> Result<u64> {
    let bytes = powershell("(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory")?;
    Ok((bytes.parse::<f64>().unwrap_or(0.0) / (1u64 << 30) as f64).round() as u64)
}

pub fn windows_version() -> Result<String> {
    powershell("$o = Get-CimInstance Win32_OperatingSystem; $o.Caption + ' ' + $o.Version")
}

/// Free space on the drive that holds `path`, in GiB.
pub fn free_gb(path: &std::path::Path) -> Result<u64> {
    let text = path.to_string_lossy();
    let drive = text.trim_start_matches(r"\\?\").chars().next().unwrap_or('C');
    let bytes = powershell(&format!("(Get-PSDrive {drive}).Free"))?;
    Ok((bytes.parse::<f64>().unwrap_or(0.0) / (1u64 << 30) as f64) as u64)
}

/// How busy the processor is, in percent of all cores, averaged over a few seconds.
pub fn processor_load() -> Result<f64> {
    let text = powershell(
        "$s = 1..4 | ForEach-Object { \
           (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter \"Name='_Total'\").PercentProcessorTime; \
           Start-Sleep -Milliseconds 700 }; \
         [int](($s | Measure-Object -Average).Average)",
    )?;
    Ok(text.parse().unwrap_or(100.0))
}

/// How busy the NVIDIA card is, in percent. `None` when there is no `nvidia-smi` to ask.
pub fn graphics_load() -> Option<f64> {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"]);
    let text = util::output(&mut command, "").ok()?;
    text.lines().filter_map(|l| l.trim().parse::<f64>().ok()).reduce(f64::max)
}
