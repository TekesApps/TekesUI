//! CLI entrypoint for the offline A2UI v1.0 consumer.
//!
//! Default (`--verify-cpu`) runs pure-CPU deterministic checks with zero GPU/GUI.
//! `--render-offscreen`, `--native` and `--native-ime` are explicit coordinator-controlled entrypoints.

mod schema_cases;

use anyhow::{Context, bail};
use tekes_ui_a2ui_consumer::cpu_replay::run_all_cpu_checks;
#[cfg(target_os = "macos")]
use tekes_ui_a2ui_consumer::fixtures::SceneKind;
#[cfg(target_os = "macos")]
use tekes_ui_tokens::Theme;

fn print_help() {
    println!(
        "tekes-ui-a2ui-consumer\n\
         \n\
         用法：\n\
           --verify-cpu                                     运行纯 CPU 离线全流程校验（默认）\n\
           --export-schema-cases                             输出目录、消息和运行时模型的离线校验样例\n\
           --export-official-target                          输出第 11 节三条目标流程的 JSON 数组\n\
           --render-offscreen <输出目录> [选项]             使用现有 Renderer::new_headless 离屏渲染\n\
               --scene all|form|form-focused|form-valid|list|error|image|layout  默认 all\n\
               --themes all|light,dark,light-ic,dark-ic                   默认 all\n\
               --scales 1,2                                               默认 1,2\n\
               --width <pt>                                               默认 840\n\
               --height <pt>                                              默认 640\n\
           --native [--scene form|form-focused|form-valid|list|error|image|layout] [--theme light|dark|light-ic|dark-ic]\n\
                                                            启动真实 macOS 原生窗口（仅受控窗口使用）\n\
           --native-ime                                     在摘要首次组字时注入一次离线更新（macOS）\n\
           --help                                           显示此帮助"
    );
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("--verify-cpu") => {
            let report = run_all_cpu_checks()?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        Some("--export-schema-cases") => {
            let cases = schema_cases::collect()?;
            println!("{}", serde_json::to_string_pretty(&cases)?);
            Ok(())
        }
        Some("--export-official-target") => {
            let frames = tekes_ui_a2ui_consumer::fixtures::official_target_frames()?;
            println!("{}", serde_json::to_string_pretty(&frames)?);
            Ok(())
        }
        Some("--help") | Some("-h") => {
            print_help();
            Ok(())
        }
        #[cfg(target_os = "macos")]
        Some("--render-offscreen") => {
            let out_dir = args
                .get(1)
                .context("--render-offscreen requires <output_dir>")?;
            let mut scenes = SceneKind::ALL.to_vec();
            let mut themes = Theme::ALL.to_vec();
            let mut scales = vec![1_u32, 2_u32];
            let mut width = 840_u32;
            let mut height = 640_u32;
            let mut i = 2usize;
            while i < args.len() {
                let flag = args[i].as_str();
                let val = args
                    .get(i + 1)
                    .with_context(|| format!("missing value for {flag}"))?;
                match flag {
                    "--scene" => {
                        scenes = if val == "all" {
                            SceneKind::ALL.to_vec()
                        } else {
                            vec![
                                SceneKind::parse(val)
                                    .with_context(|| format!("unknown scene '{val}'"))?,
                            ]
                        };
                    }
                    "--themes" => {
                        themes = if val == "all" {
                            Theme::ALL.to_vec()
                        } else {
                            val.split(',')
                                .map(|t| {
                                    tekes_ui_a2ui_consumer::render_entry::parse_theme(t.trim())
                                        .with_context(|| format!("unknown theme '{t}'"))
                                })
                                .collect::<anyhow::Result<Vec<_>>>()?
                        };
                    }
                    "--scales" => {
                        scales = val
                            .split(',')
                            .map(|s| s.trim().parse::<u32>().context("invalid scale"))
                            .collect::<anyhow::Result<Vec<_>>>()?;
                    }
                    "--width" => width = val.parse::<u32>().context("invalid width")?,
                    "--height" => height = val.parse::<u32>().context("invalid height")?,
                    other => bail!("unknown option '{other}'"),
                }
                i += 2;
            }
            let manifest = tekes_ui_a2ui_consumer::render_entry::render_offscreen_matrix(
                std::path::Path::new(out_dir),
                &scenes,
                &themes,
                &scales,
                (width, height),
            )?;
            println!("{}", serde_json::to_string_pretty(&manifest)?);
            Ok(())
        }
        #[cfg(target_os = "macos")]
        Some("--native-ime") => {
            if args.len() != 1 {
                bail!("--native-ime takes no options");
            }
            let full_args: Vec<String> = std::env::args().take(1).collect();
            tekes_ui_a2ui_consumer::apphost_embed::launch_native_ime(&full_args)
        }
        #[cfg(target_os = "macos")]
        Some("--native") => {
            let mut scene = SceneKind::Form;
            let mut theme = Theme::LIGHT;
            let mut i = 1usize;
            while i < args.len() {
                let flag = args[i].as_str();
                let val = args
                    .get(i + 1)
                    .with_context(|| format!("missing value for {flag}"))?;
                match flag {
                    "--scene" => {
                        scene = SceneKind::parse(val)
                            .with_context(|| format!("unknown scene '{val}'"))?;
                    }
                    "--theme" => {
                        theme = tekes_ui_a2ui_consumer::render_entry::parse_theme(val)
                            .with_context(|| format!("unknown theme '{val}'"))?;
                    }
                    other => bail!("unknown option '{other}'"),
                }
                i += 2;
            }
            let full_args: Vec<String> = std::env::args().take(1).collect();
            tekes_ui_a2ui_consumer::render_entry::launch_native(scene, theme, &full_args)
        }
        Some(other) => bail!("unknown argument '{other}'; run with --help"),
    }
}
