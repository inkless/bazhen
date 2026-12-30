//! `bazhen-daemon fits`: whether this build can go on with what is here, which `bazhen restart` asks the
//! installed program before it stops the one that runs. It starts nothing and changes nothing.

use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use bazhen_client::paths::{Inputs, resolve};
use bazhen_daemon::layer::Layer;
use bazhen_holder_proto::PROTOCOL_VERSION;
use bazhen_protocol::daemon::{DatabaseFit, Fits};
use bazhen_store::Fit;

/// Prints it in a line of JSON, or why it can't be told.
pub(crate) fn run(version: &str) -> ExitCode {
    match told(version) {
        Ok(fits) => {
            let printed = writeln!(std::io::stdout(), "{fits}");
            ExitCode::from(u8::from(printed.is_err()))
        }
        Err(why) => {
            let _ = writeln!(std::io::stderr(), "{why}");
            ExitCode::FAILURE
        }
    }
}

fn told(version: &str) -> Result<String, String> {
    let inputs = Inputs::current(None, rustix::process::getuid().as_raw());
    let paths = resolve(&inputs).map_err(|why| why.to_string())?;
    let path = Path::new(&paths.data).join("bazhen.db");
    let segments: Vec<_> = bazhen_daemon_bin::LAYERS
        .iter()
        .map(Layer::segment)
        .collect();
    let database = match bazhen_store::fit(&path, &segments) {
        Ok(Fit::New) => DatabaseFit::New,
        Ok(Fit::Opens) => DatabaseFit::Opens,
        Ok(Fit::Changes) => DatabaseFit::Changes,
        Ok(Fit::TooNew) => DatabaseFit::TooNew,
        Err(why) => return Err(format!("{} can't be read: {why}", path.display())),
    };
    let fits = Fits {
        version: version.to_owned(),
        holder: vec![PROTOCOL_VERSION.to_owned()],
        database,
        copy: (database == DatabaseFit::TooNew)
            .then(|| bazhen_store::copy_to_go_back_to(&path, &segments))
            .flatten()
            .and_then(|copy| copy.into_os_string().into_string().ok()),
    };
    serde_json::to_string(&fits).map_err(|why| why.to_string())
}
