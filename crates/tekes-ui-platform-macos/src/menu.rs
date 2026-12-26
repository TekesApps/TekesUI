//! 菜单的纯数据描述。引擎提供 `MenuBar`，平台层把它翻译成 NSMenu。
//!
//! 标准的应用菜单（关于、隐藏、退出）和窗口菜单（最小化、缩放、关闭、全屏）由平台层
//! 自动生成，使用 AppKit 标准 selector，不需要引擎参与；这里只描述引擎自己的菜单，
//! 默认放在应用菜单与窗口菜单之间；显式应用贡献放入标准应用菜单。

use std::collections::HashSet;
use std::fmt;

use crate::event::Modifiers;

/// 引擎定义的命令编号。菜单项被选中时以 `Event::Command` 投递。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(pub u32);

/// 菜单项的快捷键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEquivalent {
    /// 不带 Shift 的那个键，例如 `'1'`、`'k'`。字母不分大小写，平台层统一转小写。
    pub key: char,
    pub modifiers: Modifiers,
}

impl KeyEquivalent {
    pub fn command(key: char) -> Self {
        KeyEquivalent {
            key,
            modifiers: Modifiers::COMMAND,
        }
    }

    pub fn new(key: char, modifiers: Modifiers) -> Self {
        KeyEquivalent { key, modifiers }
    }

    /// 交给 `NSMenuItem.keyEquivalent` 的字符串。
    pub fn ns_key(self) -> String {
        self.key.to_lowercase().collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuCommand {
    pub title: String,
    pub command: CommandId,
    pub key_equivalent: Option<KeyEquivalent>,
    /// 初始勾选状态。运行中用 `Window::set_command_checked` 修改。
    pub checked: bool,
}

impl MenuCommand {
    pub fn new(title: impl Into<String>, command: CommandId) -> Self {
        MenuCommand {
            title: title.into(),
            command,
            key_equivalent: None,
            checked: false,
        }
    }

    pub fn key(mut self, key_equivalent: KeyEquivalent) -> Self {
        self.key_equivalent = Some(key_equivalent);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Command(MenuCommand),
    Separator,
    Submenu(Menu),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
    /// Contribute items after About in the standard application menu instead
    /// of creating a top-level menu. Its title does not rename the app menu.
    pub application_menu: bool,
}

impl Menu {
    pub fn new(title: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Menu {
            title: title.into(),
            items,
            application_menu: false,
        }
    }
    pub fn in_application_menu(mut self) -> Self {
        self.application_menu = true;
        self
    }

    pub fn find_command_by_title(&self, title: &str) -> Option<CommandId> {
        self.items.iter().find_map(|item| match item {
            MenuItem::Command(command) if command.title == title => Some(command.command),
            MenuItem::Command(_) | MenuItem::Separator => None,
            MenuItem::Submenu(submenu) => submenu.find_command_by_title(title),
        })
    }
}

/// 引擎提供的菜单栏描述。可以为空，空时只有标准的应用菜单和窗口菜单。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuBar {
    pub menus: Vec<Menu>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuError {
    /// 同一个 `CommandId` 出现了不止一次，`set_command_checked` 会有歧义。
    DuplicateCommand(CommandId),
    EmptyTitle,
    MaxDepthExceeded,
}

impl fmt::Display for MenuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MenuError::DuplicateCommand(id) => write!(f, "菜单里命令 {} 出现了多次", id.0),
            MenuError::EmptyTitle => write!(f, "菜单或菜单项的标题为空"),
            MenuError::MaxDepthExceeded => write!(f, "菜单子菜单嵌套层级超过上限"),
        }
    }
}

impl std::error::Error for MenuError {}

const MAX_SUBMENU_DEPTH: usize = 16;

fn collect_item_commands<'a>(items: &'a [MenuItem], out: &mut Vec<&'a MenuCommand>) {
    for item in items {
        match item {
            MenuItem::Command(command) => out.push(command),
            MenuItem::Separator => {}
            MenuItem::Submenu(submenu) => collect_menu_commands(submenu, out),
        }
    }
}

fn collect_menu_commands<'a>(menu: &'a Menu, out: &mut Vec<&'a MenuCommand>) {
    collect_item_commands(&menu.items, out);
}

fn validate_items(
    items: &[MenuItem],
    seen: &mut HashSet<CommandId>,
    depth: usize,
) -> Result<(), MenuError> {
    if depth > MAX_SUBMENU_DEPTH {
        return Err(MenuError::MaxDepthExceeded);
    }
    for item in items {
        match item {
            MenuItem::Command(command) => {
                if command.title.is_empty() {
                    return Err(MenuError::EmptyTitle);
                }
                if !seen.insert(command.command) {
                    return Err(MenuError::DuplicateCommand(command.command));
                }
            }
            MenuItem::Separator => {}
            MenuItem::Submenu(submenu) => validate_menu(submenu, seen, depth + 1)?,
        }
    }
    Ok(())
}

fn validate_menu(
    menu: &Menu,
    seen: &mut HashSet<CommandId>,
    depth: usize,
) -> Result<(), MenuError> {
    if depth > MAX_SUBMENU_DEPTH {
        return Err(MenuError::MaxDepthExceeded);
    }
    if menu.title.is_empty() {
        return Err(MenuError::EmptyTitle);
    }
    validate_items(&menu.items, seen, depth)
}

impl MenuBar {
    /// 依次遍历所有命令项。
    pub fn commands(&self) -> impl Iterator<Item = &MenuCommand> {
        self.commands_with_file_items(&[])
    }

    /// 依次遍历引擎菜单及显式标准 File 菜单贡献中的所有命令项。
    pub fn commands_with_file_items<'a>(
        &'a self,
        file_items: &'a [MenuItem],
    ) -> impl Iterator<Item = &'a MenuCommand> {
        let mut out = Vec::new();
        for menu in &self.menus {
            collect_menu_commands(menu, &mut out);
        }
        collect_item_commands(file_items, &mut out);
        out.into_iter()
    }

    pub fn find_command_by_title(&self, title: &str) -> Option<CommandId> {
        self.menus
            .iter()
            .find_map(|menu| menu.find_command_by_title(title))
    }

    /// 检查描述是否自洽：标题非空、命令编号唯一、嵌套深度不超过上限。
    pub fn validate(&self) -> Result<(), MenuError> {
        self.validate_with_file_items(&[])
    }

    /// 同时校验引擎菜单与显式贡献给系统 File 菜单的命令项。
    pub fn validate_with_file_items(&self, file_items: &[MenuItem]) -> Result<(), MenuError> {
        let mut seen = HashSet::new();
        for menu in &self.menus {
            validate_menu(menu, &mut seen, 0)?;
        }
        validate_items(file_items, &mut seen, 0)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MenuBar {
        MenuBar {
            menus: vec![Menu::new(
                "View",
                vec![
                    MenuItem::Command(
                        MenuCommand::new("Light", CommandId(1))
                            .key(KeyEquivalent::command('1'))
                            .checked(true),
                    ),
                    MenuItem::Command(MenuCommand::new("Dark", CommandId(2))),
                    MenuItem::Separator,
                    MenuItem::Command(MenuCommand::new("Increase Contrast", CommandId(3))),
                ],
            )],
        }
    }

    #[test]
    fn validate_ok() {
        assert_eq!(sample().validate(), Ok(()));
        assert_eq!(MenuBar::default().validate(), Ok(()));
    }

    #[test]
    fn commands_skip_separators() {
        let ids: Vec<_> = sample().commands().map(|c| c.command.0).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn duplicate_command_rejected() {
        let mut bar = sample();
        bar.menus[0]
            .items
            .push(MenuItem::Command(MenuCommand::new("Again", CommandId(2))));
        assert_eq!(
            bar.validate(),
            Err(MenuError::DuplicateCommand(CommandId(2)))
        );
    }

    #[test]
    fn application_contribution_keeps_shortcut_and_checks_ids_across_placements() {
        let mut bar = sample();
        assert!(!bar.menus[0].application_menu);
        bar.menus.push(
            Menu::new(
                "Preferences",
                vec![MenuItem::Command(
                    MenuCommand::new("Settings…", CommandId(4)).key(KeyEquivalent::command(',')),
                )],
            )
            .in_application_menu(),
        );
        assert_eq!(bar.validate(), Ok(()));
        assert!(bar.menus[1].application_menu);
        // Public struct-literal compatibility for both Menu and MenuBar.
        let custom_file = Menu {
            title: "File".to_owned(),
            items: vec![MenuItem::Command(MenuCommand::new(
                "Custom Export",
                CommandId(20),
            ))],
            application_menu: false,
        };
        let localized_custom = Menu {
            title: "文件".to_owned(),
            items: vec![MenuItem::Command(MenuCommand::new(
                "自定义导出",
                CommandId(21),
            ))],
            application_menu: false,
        };
        let literal_bar = MenuBar {
            menus: vec![custom_file, localized_custom],
        };
        let file_items = vec![MenuItem::Command(
            MenuCommand::new("保存", CommandId(10)).key(KeyEquivalent::command('s')),
        )];
        assert_eq!(literal_bar.validate_with_file_items(&file_items), Ok(()));
        assert_eq!(literal_bar.menus.len(), 2);
        let ids: Vec<_> = literal_bar
            .commands_with_file_items(&file_items)
            .map(|c| c.command.0)
            .collect();
        assert_eq!(ids, [20, 21, 10]);
        // Duplicate command ID across top-level Menu and explicit file_items is rejected.
        let dup_file_items = vec![MenuItem::Command(MenuCommand::new("Save", CommandId(20)))];
        assert_eq!(
            literal_bar.validate_with_file_items(&dup_file_items),
            Err(MenuError::DuplicateCommand(CommandId(20)))
        );
        // Empty title inside explicit file_items is rejected.
        let empty_file_items = vec![MenuItem::Command(MenuCommand::new("", CommandId(30)))];
        assert_eq!(
            literal_bar.validate_with_file_items(&empty_file_items),
            Err(MenuError::EmptyTitle)
        );
        let mut with_file = sample();
        assert_eq!(with_file.validate_with_file_items(&file_items), Ok(()));
        with_file.menus[0]
            .items
            .push(MenuItem::Command(MenuCommand::new(
                "Collide",
                CommandId(10),
            )));
        assert_eq!(
            with_file.validate_with_file_items(&file_items),
            Err(MenuError::DuplicateCommand(CommandId(10)))
        );
        let settings = bar
            .commands()
            .find(|command| command.command == CommandId(4))
            .unwrap();
        assert_eq!(settings.key_equivalent, Some(KeyEquivalent::command(',')));
        bar.menus[1].items.push(MenuItem::Command(MenuCommand::new(
            "Duplicate",
            CommandId(1),
        )));
        assert_eq!(
            bar.validate(),
            Err(MenuError::DuplicateCommand(CommandId(1)))
        );
    }

    #[test]
    fn empty_titles_rejected() {
        let mut bar = sample();
        bar.menus[0].title.clear();
        assert_eq!(bar.validate(), Err(MenuError::EmptyTitle));
        let bar = MenuBar {
            menus: vec![Menu::new(
                "X",
                vec![MenuItem::Command(MenuCommand::new("", CommandId(1)))],
            )],
        };
        assert_eq!(bar.validate(), Err(MenuError::EmptyTitle));
    }

    #[test]
    fn key_equivalent_is_lowercase() {
        assert_eq!(KeyEquivalent::command('K').ns_key(), "k");
        assert_eq!(KeyEquivalent::command('1').ns_key(), "1");
    }

    #[test]
    fn submenu_validation_commands_and_find_by_title() {
        let bar = MenuBar {
            menus: vec![Menu::new(
                "Containers",
                vec![
                    MenuItem::Command(MenuCommand::new("Show / Hide Others", CommandId(10))),
                    MenuItem::Separator,
                    MenuItem::Submenu(Menu::new(
                        "Tools",
                        vec![
                            MenuItem::Command(MenuCommand::new("Select logs", CommandId(11))),
                            MenuItem::Submenu(Menu::new(
                                "Nested",
                                vec![MenuItem::Command(MenuCommand::new(
                                    "Inspect trace",
                                    CommandId(12),
                                ))],
                            )),
                        ],
                    )),
                ],
            )],
        };
        assert_eq!(bar.validate(), Ok(()));
        let ids: Vec<_> = bar.commands().map(|c| c.command.0).collect();
        assert_eq!(ids, [10, 11, 12]);
        assert_eq!(
            bar.find_command_by_title("Show / Hide Others"),
            Some(CommandId(10))
        );
        assert_eq!(
            bar.find_command_by_title("Select logs"),
            Some(CommandId(11))
        );
        assert_eq!(
            bar.find_command_by_title("Inspect trace"),
            Some(CommandId(12))
        );
        assert_eq!(bar.find_command_by_title("Missing"), None);

        let mut dup = bar.clone();
        if let MenuItem::Submenu(sub) = &mut dup.menus[0].items[2] {
            sub.items.push(MenuItem::Command(MenuCommand::new(
                "Duplicate",
                CommandId(10),
            )));
        }
        assert_eq!(
            dup.validate(),
            Err(MenuError::DuplicateCommand(CommandId(10)))
        );

        let mut empty_sub_title = bar.clone();
        if let MenuItem::Submenu(sub) = &mut empty_sub_title.menus[0].items[2] {
            sub.title.clear();
        }
        assert_eq!(empty_sub_title.validate(), Err(MenuError::EmptyTitle));

        let mut empty_sub_cmd = bar;
        if let MenuItem::Submenu(sub) = &mut empty_sub_cmd.menus[0].items[2] {
            sub.items
                .push(MenuItem::Command(MenuCommand::new("", CommandId(99))));
        }
        assert_eq!(empty_sub_cmd.validate(), Err(MenuError::EmptyTitle));

        // Depth 16 passes, depth 17 is rejected.
        let mut deep = Menu::new(
            "Leaf",
            vec![MenuItem::Command(MenuCommand::new("Deep", CommandId(1)))],
        );
        for level in (1..=16).rev() {
            deep = Menu::new(format!("L{level}"), vec![MenuItem::Submenu(deep)]);
        }
        let ok_bar = MenuBar {
            menus: vec![deep.clone()],
        };
        assert_eq!(ok_bar.validate(), Ok(()));

        let too_deep = MenuBar {
            menus: vec![Menu::new("L0", vec![MenuItem::Submenu(deep)])],
        };
        assert_eq!(too_deep.validate(), Err(MenuError::MaxDepthExceeded));
    }
}
