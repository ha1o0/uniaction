use super::models::*;
use process_wrap::tokio::{ChildWrapper,CommandWrap,KillOnDrop};
use tokio::process::Command;

pub struct ProcessControl {
    #[cfg(not(windows))] pid:u32,
    #[cfg(windows)] job:process_wrap::tokio::JobObjectHandle,
}
impl ProcessControl {
    pub fn terminate(&self)->Result<()> {
        #[cfg(windows)] {self.job.terminate(1).map_err(|e|e.to_string())}
        #[cfg(not(windows))] {super::local::kill_tree(self.pid)}
    }
}
pub fn spawn(command:Command)->Result<(Box<dyn ChildWrapper>,ProcessControl)> {
    let mut wrapped=CommandWrap::from(command);wrapped.wrap(KillOnDrop);
    #[cfg(windows)] {wrapped.wrap(process_wrap::tokio::CreationFlags(0x08000000)).wrap(process_wrap::tokio::JobObject);}
    #[cfg(not(windows))] {wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());}
    let child=wrapped.spawn().map_err(|e|format!("无法启动进程组：{e}"))?;
    #[cfg(windows)] let control={
        let job=(child.as_ref() as &dyn std::any::Any).downcast_ref::<process_wrap::tokio::JobObjectChild>().ok_or("进程 Job Object 未初始化")?.job_handle().clone();
        ProcessControl{job}
    };
    #[cfg(not(windows))] let control=ProcessControl{pid:child.id().ok_or("无法读取进程 ID")?};
    Ok((child,control))
}
