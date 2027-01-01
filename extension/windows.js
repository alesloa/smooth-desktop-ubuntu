// Windows of other programs and the numbers Smooth knows them by. `Meta.Window.get_id()` counts up for as long as
// GNOME Shell runs, so a number never comes to mean another window.
export const idOf = w => w ? w.get_id() : 0;

// Only windows that are still managed: one that is fading out has an actor, but nothing can be asked of it any more.
export function windowById(id) {
    if (!id)
        return null;
    return global.display.list_all_windows().find(w => w.get_id() === id) ?? null;
}
