// Starting apps: what `platform/apps.rs` asks for. GNOME Shell starts them itself, so that they are apps of their own,
// may take the keyboard, and open another window if they are running already.
import Shell from 'gi://Shell';

export function make() {
    return {
        methods: {
            'apps.launch': ({id, action, files}) => {
                const app = Shell.AppSystem.get_default().lookup_app(id);
                if (!app)
                    throw new Error(`there is no ${id}`);
                // Nobody has pressed a key or a button in GNOME for this, so it has to be told that it is new. Otherwise
                // an app that is running already stays behind the others.
                const time = global.display.get_current_time_roundtrip();
                const actions = app.app_info.list_actions();
                if (action)
                    app.launch_action(action, time, -1);
                else if (files?.length)
                    app.app_info.launch_uris(files, global.create_app_launch_context(time, -1));
                else if (actions.includes('new-window'))
                    app.launch_action('new-window', time, -1);
                else if (app.action_group?.has_action('app.new-window'))
                    app.open_new_window(-1);
                else
                    app.launch(time, -1, Shell.AppLaunchGpu.APP_PREF);
                return true;
            },
        },
    };
}
