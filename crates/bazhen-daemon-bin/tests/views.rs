//! The views the daemon serves beside the layers it ships: none reaches an agent.

use bazhen_daemon::config::LaunchLimits;
use bazhen_daemon::testing::{Daemon, ViewRead, pull, try_runtime};
use bazhen_daemon_bin::LAYERS;

#[test]
fn refuses_an_agent_every_view_the_daemon_serves_beside_the_layers_it_ships() {
    let f = Daemon::try_layered(pull(), LaunchLimits::default(), 100, &LAYERS).unwrap();
    let shell = "term_01900000000070008000000000000001";
    let task = "task_01900000000070008000000000000001";
    let seeded = format!(
        "INSERT INTO terminals (id, host_id, environment_id, state, generation, runtime, locator,
           kind, cwd, created_event_id, updated_event_id)
           SELECT '{shell}', h.id, a.environment_id, 'running', 0, 'tmux', '{{}}', 'shell', '/',
             (SELECT max(id) FROM events), (SELECT max(id) FROM events)
           FROM host h JOIN agent_sessions a ON a.id = '{to}';
         INSERT INTO tasks (id, title, brief, state, created_event_id, updated_event_id, created_by)
           VALUES ('{task}', 'Ship', 'Ship it.', 'open', 1, 1, 'human');",
        to = f.to.as_str()
    );
    try_runtime()
        .unwrap()
        .block_on(
            f.store()
                .run(move |store| store.write(|w| w.connection().execute_batch(&seeded))),
        )
        .unwrap()
        .unwrap();
    let args = [
        ("agent", format!("?id={}", f.to.as_str())),
        ("shell", format!("?id={shell}")),
        ("work.task", format!("?id={task}")),
        ("work.prefix", "?name=lark".to_owned()),
    ];
    let read = f.try_views_read(&LAYERS, &args).unwrap();
    let layered: Vec<String> = LAYERS
        .iter()
        .flat_map(|layer| layer.views)
        .map(|view| format!("/v1/views/{}", view.name))
        .collect();
    let unread: Vec<&String> = layered
        .iter()
        .filter(|path| {
            !read
                .iter()
                .any(|read| read.path.split('?').next() == Some(path.as_str()))
        })
        .collect();
    let let_through: Vec<&ViewRead> = read
        .iter()
        .filter(|read| (read.agent, read.human) != (403, 200))
        .collect();
    assert_eq!(
        (layered.is_empty(), unread, let_through),
        (false, Vec::<&String>::new(), Vec::<&ViewRead>::new()),
        "{read:?}"
    );
}
