//! 把 `MenuBar` 描述翻译成 NSMenu，并附带标准的应用菜单与窗口菜单。
//!
//! 标准项直接使用 AppKit 的标准 selector，target 为 nil，沿响应链找到处理者
//! （`terminate:` 到 NSApplication，`performClose:` 到窗口……），不需要引擎参与。
//! 引擎的命令项统一指向委托的 `menuItemSelected:`，用 `tag` 携带 `CommandId`。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu,
    NSMenuItem,
};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::event::Modifiers;
use crate::menu::{CommandId, Menu, MenuBar, MenuCommand, MenuItem};

/// 引擎命令项的 action。
pub(crate) fn command_action() -> Sel {
    sel!(menuItemSelected:)
}

pub(crate) fn reopen_action() -> Sel {
    sel!(tekesReopenMainWindow:)
}

pub(crate) fn close_shortcut_action() -> Sel {
    sel!(tekesCloseShortcut:)
}

fn ns_modifiers(m: Modifiers) -> NSEventModifierFlags {
    NSEventModifierFlags::from_bits_retain(m.to_ns_flags())
}

fn new_menu(mtm: MainThreadMarker, title: &str) -> Retained<NSMenu> {
    NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title))
}

fn new_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
    modifiers: Modifiers,
) -> Retained<NSMenuItem> {
    // SAFETY: action 要么为 None，要么是下面各调用点传入的合法 selector，
    // 参数（单个 sender）与 AppKit 约定一致。
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    };
    if !key.is_empty() {
        item.setKeyEquivalentModifierMask(ns_modifiers(modifiers));
    }
    item
}

/// 顶层菜单项：挂着一个子菜单。
fn top_level(mtm: MainThreadMarker, submenu: &NSMenu) -> Retained<NSMenuItem> {
    let item = new_item(mtm, "", None, "", Modifiers::NONE);
    item.setSubmenu(Some(submenu));
    item
}

fn command_item(
    mtm: MainThreadMarker,
    target: &AnyObject,
    c: &MenuCommand,
) -> Retained<NSMenuItem> {
    let (key, mods) = match c.key_equivalent {
        Some(k) => (k.ns_key(), k.modifiers),
        None => (String::new(), Modifiers::NONE),
    };
    let item = new_item(mtm, &c.title, Some(command_action()), &key, mods);
    // SAFETY: target 是委托对象，它在应用生命周期内存活，menu item 对 target 是弱引用。
    unsafe { item.setTarget(Some(target)) };
    item.setTag(c.command.0 as isize);
    item.setState(if c.checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    item
}

fn app_menu(
    mtm: MainThreadMarker,
    app_name: &str,
    target: &AnyObject,
    about: Option<&MenuCommand>,
) -> Retained<NSMenu> {
    let menu = new_menu(mtm, app_name);
    let cmd = Modifiers::COMMAND;
    let cmd_opt = Modifiers {
        alt: true,
        ..Modifiers::COMMAND
    };
    let about_item = match about {
        Some(command) => command_item(mtm, target, command),
        None => new_item(
            mtm,
            &format!("About {app_name}"),
            Some(sel!(orderFrontStandardAboutPanel:)),
            "",
            Modifiers::NONE,
        ),
    };
    menu.addItem(&about_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&new_item(
        mtm,
        &format!("Hide {app_name}"),
        Some(sel!(hide:)),
        "h",
        cmd,
    ));
    menu.addItem(&new_item(
        mtm,
        "Hide Others",
        Some(sel!(hideOtherApplications:)),
        "h",
        cmd_opt,
    ));
    menu.addItem(&new_item(
        mtm,
        "Show All",
        Some(sel!(unhideAllApplications:)),
        "",
        Modifiers::NONE,
    ));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&new_item(
        mtm,
        &format!("Quit {app_name}"),
        Some(sel!(terminate:)),
        "q",
        cmd,
    ));
    menu
}

fn file_menu(mtm: MainThreadMarker, target: &AnyObject) -> Retained<NSMenu> {
    let menu = new_menu(mtm, "File");
    let cmd = Modifiers::COMMAND;

    let new_window = new_item(mtm, "New Window", Some(reopen_action()), "n", cmd);
    // SAFETY: target 是主应用委托，它在应用生命周期内存活；run() 结束时会调用 detach_target 解绑。
    unsafe { new_window.setTarget(Some(target)) };
    menu.addItem(&new_window);

    menu.addItem(&NSMenuItem::separatorItem(mtm));

    let close_window = new_item(mtm, "Close Window", Some(close_shortcut_action()), "w", cmd);
    // SAFETY: 同上，动态标题和路由由主应用委托统一处理。
    unsafe { close_window.setTarget(Some(target)) };
    menu.addItem(&close_window);

    menu
}

fn edit_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = new_menu(mtm, "Edit");
    let cmd = Modifiers::COMMAND;
    let cmd_shift = Modifiers {
        shift: true,
        ..Modifiers::COMMAND
    };
    menu.addItem(&new_item(mtm, "Undo", Some(sel!(undo:)), "z", cmd));
    menu.addItem(&new_item(mtm, "Redo", Some(sel!(redo:)), "z", cmd_shift));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&new_item(mtm, "Cut", Some(sel!(cut:)), "x", cmd));
    menu.addItem(&new_item(mtm, "Copy", Some(sel!(copy:)), "c", cmd));
    menu.addItem(&new_item(mtm, "Paste", Some(sel!(paste:)), "v", cmd));
    menu.addItem(&new_item(
        mtm,
        "Paste and Match Style",
        Some(sel!(pasteAsPlainText:)),
        "v",
        Modifiers {
            alt: true,
            ..cmd_shift
        },
    ));
    menu.addItem(&new_item(
        mtm,
        "Delete",
        Some(sel!(delete:)),
        "",
        Modifiers::NONE,
    ));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&new_item(
        mtm,
        "Select All",
        Some(sel!(selectAll:)),
        "a",
        cmd,
    ));
    menu
}

fn window_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = new_menu(mtm, "Window");
    let cmd = Modifiers::COMMAND;
    menu.addItem(&new_item(
        mtm,
        "Minimize",
        Some(sel!(performMiniaturize:)),
        "m",
        cmd,
    ));
    menu.addItem(&new_item(
        mtm,
        "Zoom",
        Some(sel!(performZoom:)),
        "",
        Modifiers::NONE,
    ));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&new_item(
        mtm,
        "Enter Full Screen",
        Some(sel!(toggleFullScreen:)),
        "f",
        Modifiers {
            control: true,
            ..Modifiers::COMMAND
        },
    ));
    menu
}

const ENGINE_MENU_TAG: isize = -0x544b;

fn build_menu_item(
    mtm: MainThreadMarker,
    item: &MenuItem,
    target: &AnyObject,
    tag_engine: bool,
) -> Retained<NSMenuItem> {
    match item {
        MenuItem::Command(command) => command_item(mtm, target, command),
        MenuItem::Separator => {
            let item = NSMenuItem::separatorItem(mtm);
            if tag_engine {
                item.setTag(ENGINE_MENU_TAG);
            }
            item
        }
        MenuItem::Submenu(sub) => {
            let submenu = new_menu(mtm, &sub.title);
            populate_menu_items(mtm, &submenu, &sub.items, target, tag_engine);
            let item = top_level(mtm, &submenu);
            item.setTitle(&NSString::from_str(&sub.title));
            if tag_engine {
                item.setTag(ENGINE_MENU_TAG);
            }
            item
        }
    }
}

fn populate_menu_items(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    items: &[MenuItem],
    target: &AnyObject,
    tag_engine: bool,
) {
    for item in items {
        menu.addItem(&build_menu_item(mtm, item, target, tag_engine));
    }
}

/// About and its separator are app-wide even when About uses command_action().
/// Only replace window contributions below them.
fn replace_application_items(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    bar: &MenuBar,
    target: &AnyObject,
) {
    let old: Vec<_> = menu
        .itemArray()
        .iter()
        .skip(2)
        .filter(|item| item.action() == Some(command_action()) || item.tag() == ENGINE_MENU_TAG)
        .collect();
    for item in old {
        menu.removeItem(&item);
    }
    // Standard About and its separator occupy positions zero and one.
    let mut index = 2;
    for item in bar
        .menus
        .iter()
        .filter(|menu| menu.application_menu)
        .flat_map(|menu| &menu.items)
    {
        let item = build_menu_item(mtm, item, target, true);
        menu.insertItem_atIndex(&item, index);
        index += 1;
    }
    if index > 2 {
        let separator = NSMenuItem::separatorItem(mtm);
        separator.setTag(ENGINE_MENU_TAG);
        menu.insertItem_atIndex(&separator, index);
    }
}

/// Replace only engine contributions inside the standard File menu.
/// Standard New Window, its separator, and Close Window retain their identities.
fn replace_file_items(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    file_items: &[MenuItem],
    target: &AnyObject,
) {
    let old: Vec<_> = menu
        .itemArray()
        .iter()
        .filter(|item| item.action() == Some(command_action()) || item.tag() == ENGINE_MENU_TAG)
        .collect();
    for item in old {
        menu.removeItem(&item);
    }
    if file_items.is_empty() {
        return;
    }
    let separator = NSMenuItem::separatorItem(mtm);
    separator.setTag(ENGINE_MENU_TAG);
    menu.addItem(&separator);
    for item in file_items {
        menu.addItem(&build_menu_item(mtm, item, target, true));
    }
}

/// 构建整条菜单栏并安装到 NSApplication。
pub(crate) fn install(
    mtm: MainThreadMarker,
    app_name: &str,
    bar: &MenuBar,
    file_items: &[MenuItem],
    target: &AnyObject,
    about: Option<&MenuCommand>,
) {
    let app = NSApplication::sharedApplication(mtm);
    let main = new_menu(mtm, "MainMenu");

    let application = app_menu(mtm, app_name, target, about);
    replace_application_items(mtm, &application, bar, target);
    main.addItem(&top_level(mtm, &application));

    let file = file_menu(mtm, target);
    replace_file_items(mtm, &file, file_items, target);
    let file_item = top_level(mtm, &file);
    file_item.setTitle(&NSString::from_str("File"));
    main.addItem(&file_item);

    let edit = edit_menu(mtm);
    let edit_item = top_level(mtm, &edit);
    edit_item.setTitle(&NSString::from_str("Edit"));
    main.addItem(&edit_item);

    for m in bar.menus.iter().filter(|menu| !menu.application_menu) {
        let submenu = new_menu(mtm, &m.title);
        populate_menu_items(mtm, &submenu, &m.items, target, false);
        let top = top_level(mtm, &submenu);
        top.setTitle(&NSString::from_str(&m.title));
        top.setTag(ENGINE_MENU_TAG);
        main.addItem(&top);
    }

    let window = window_menu(mtm);
    let window_item = top_level(mtm, &window);
    window_item.setTitle(&NSString::from_str("Window"));
    main.addItem(&window_item);

    app.setMainMenu(Some(&main));
    // 让 AppKit 自动往窗口菜单末尾追加打开的窗口列表。
    app.setWindowsMenu(Some(&window));
}

fn about_command(application: &NSMenu) -> Option<Retained<NSMenuItem>> {
    application
        .itemAtIndex(0)
        .filter(|item| item.action() == Some(command_action()))
}

pub(crate) fn validate_about_id_with_file_items(
    bar: &MenuBar,
    file_items: &[MenuItem],
    id: CommandId,
) -> Result<(), &'static str> {
    if bar
        .commands_with_file_items(file_items)
        .any(|command| command.command == id)
    {
        return Err("menu bar reuses the application About command ID");
    }
    Ok(())
}

/// Replace only engine contributions. AppKit's standard menus and window list
/// retain their object identities and responder-chain actions.
pub(crate) fn replace_engine_menus(
    mtm: MainThreadMarker,
    bar: &MenuBar,
    file_items: &[MenuItem],
    target: &AnyObject,
) -> Result<(), &'static str> {
    let app = NSApplication::sharedApplication(mtm);
    let main = app.mainMenu().ok_or("application menu is not installed")?;
    let application = main
        .itemAtIndex(0)
        .and_then(|item| item.submenu())
        .ok_or("standard application submenu is unavailable")?;
    if let Some(about) = about_command(&application) {
        validate_about_id_with_file_items(bar, file_items, CommandId(about.tag() as u32))?;
    }
    let old: Vec<_> = main
        .itemArray()
        .iter()
        .filter(|item| item.tag() == ENGINE_MENU_TAG)
        .collect();
    for item in old {
        main.removeItem(&item);
    }
    replace_application_items(mtm, &application, bar, target);
    let file = main
        .itemAtIndex(1)
        .and_then(|item| item.submenu())
        .ok_or("standard file submenu is unavailable")?;
    replace_file_items(mtm, &file, file_items, target);
    for (index, menu) in bar
        .menus
        .iter()
        .filter(|menu| !menu.application_menu)
        .enumerate()
    {
        let submenu = new_menu(mtm, &menu.title);
        populate_menu_items(mtm, &submenu, &menu.items, target, false);
        let top = top_level(mtm, &submenu);
        top.setTitle(&NSString::from_str(&menu.title));
        top.setTag(ENGINE_MENU_TAG);
        // Position 0 is Application menu, position 1 is File, position 2 is Edit.
        main.insertItem_atIndex(&top, (index + 3) as isize);
    }
    Ok(())
}

fn find_item_by_action(menu: &NSMenu, action: Sel) -> Option<Retained<NSMenuItem>> {
    for item in menu.itemArray().iter() {
        if let Some(sub) = item.submenu()
            && let Some(found) = find_item_by_action(&sub, action)
        {
            return Some(found);
        }
        if item.action() == Some(action) {
            return Some(item);
        }
    }
    None
}

pub(crate) fn find_action_item(mtm: MainThreadMarker, action: Sel) -> Option<Retained<NSMenuItem>> {
    let main = NSApplication::sharedApplication(mtm).mainMenu()?;
    find_item_by_action(&main, action)
}

pub(crate) fn set_close_menu_title(mtm: MainThreadMarker, title: &str) {
    let Some(item) = find_action_item(mtm, close_shortcut_action()) else {
        return;
    };
    if item.title().to_string() != title {
        item.setTitle(&NSString::from_str(title));
    }
}

fn detach_target_in_menu(menu: &NSMenu, target: *const AnyObject) {
    for item in menu.itemArray().iter() {
        if let Some(sub) = item.submenu() {
            detach_target_in_menu(&sub, target);
        }
        if item
            .target()
            .as_deref()
            .is_some_and(|current| std::ptr::eq(current, target))
        {
            // SAFETY: clears menu item target during App::run teardown.
            unsafe { item.setTarget(None) };
        }
    }
}

pub(crate) fn detach_target(mtm: MainThreadMarker, target: &AnyObject) {
    if let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() {
        detach_target_in_menu(&main, target as *const AnyObject);
    }
}

fn find_command(menu: &NSMenu, id: isize) -> Option<Retained<NSMenuItem>> {
    for item in menu.itemArray().iter() {
        if let Some(sub) = item.submenu()
            && let Some(found) = find_command(&sub, id)
        {
            return Some(found);
        }
        if item.action() == Some(command_action()) && item.tag() == id {
            return Some(item);
        }
    }
    None
}

/// 修改命令项的勾选状态，不存在时返回 false。
pub(crate) fn set_command_checked(
    mtm: MainThreadMarker,
    command: CommandId,
    checked: bool,
) -> bool {
    let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return false;
    };
    match find_command(&main, command.0 as isize) {
        Some(item) => {
            item.setState(if checked {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            true
        }
        None => false,
    }
}

/// 读取命令项的勾选状态，不存在时返回 None（测试用）。
pub(crate) fn is_command_checked(mtm: MainThreadMarker, command: CommandId) -> Option<bool> {
    let main = NSApplication::sharedApplication(mtm).mainMenu()?;
    find_command(&main, command.0 as isize).map(|i| i.state() == NSControlStateValueOn)
}

fn first_command_id(menu: &Menu) -> Option<isize> {
    menu.items.iter().find_map(|item| match item {
        MenuItem::Command(c) => Some(c.command.0 as isize),
        MenuItem::Separator => None,
        MenuItem::Submenu(sub) => first_command_id(sub),
    })
}

fn update_item_titles(scope: &NSMenu, items: &[MenuItem]) {
    for item in items {
        match item {
            MenuItem::Command(c) => {
                if let Some(native) = find_command(scope, c.command.0 as isize) {
                    native.setTitle(&NSString::from_str(&c.title));
                }
            }
            MenuItem::Separator => {}
            MenuItem::Submenu(sub) => {
                let mut next_scope = None;
                if let Some(anchor) = first_command_id(sub) {
                    for candidate in scope.itemArray() {
                        if let Some(submenu) = candidate.submenu()
                            && find_command(&submenu, anchor).is_some()
                        {
                            candidate.setTitle(&NSString::from_str(&sub.title));
                            submenu.setTitle(&NSString::from_str(&sub.title));
                            next_scope = Some(submenu);
                            break;
                        }
                    }
                }
                if let Some(submenu) = next_scope {
                    update_item_titles(&submenu, &sub.items);
                } else {
                    update_item_titles(scope, &sub.items);
                }
            }
        }
    }
}

/// Update engine-owned copy without reinstalling menus or changing targets/keys.
pub(crate) fn update_titles(mtm: MainThreadMarker, bar: &MenuBar, file_items: &[MenuItem]) {
    let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return;
    };
    for menu in &bar.menus {
        let mut target_scope = None;
        if let Some(anchor) = first_command_id(menu).filter(|_| !menu.application_menu) {
            for root in main.itemArray() {
                if let Some(submenu) = root.submenu()
                    && find_command(&submenu, anchor).is_some()
                {
                    root.setTitle(&NSString::from_str(&menu.title));
                    submenu.setTitle(&NSString::from_str(&menu.title));
                    target_scope = Some(submenu);
                    break;
                }
            }
        }
        if let Some(submenu) = target_scope {
            update_item_titles(&submenu, &menu.items);
        } else {
            update_item_titles(&main, &menu.items);
        }
    }
    if !file_items.is_empty()
        && let Some(file_submenu) = main.itemAtIndex(1).and_then(|item| item.submenu())
    {
        update_item_titles(&file_submenu, file_items);
    }
}
