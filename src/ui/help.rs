use super::*;
use gpui_kit::base::FocusTrapElement;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Topic {
    Start,
    Reuse,
    Troubleshooting,
    License,
}

impl Topic {
    fn entries(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Start => &[
                (
                    "先试一次本地记账",
                    "按 Ctrl + T 选择「日常支出账本」。填一笔金额和分类，点「记一笔」并确认。再次打开同一工具就能接着记，无需模型账号。",
                ),
                (
                    "把一次对话做成工具",
                    "点指令框左边的来源，选择已登录的 CLI 或配置模型 API。试着输入下面这句话。",
                ),
                (
                    "可以这样说",
                    "做一个每周复盘工具。填写本周目标、完成情况、卡点和下周行动。点保存后在本机按日期列出历次复盘。",
                ),
                (
                    "改到顺手再固定",
                    "继续说「删掉说明，把下周行动改成多行输入」。右键已保存的标签，选择「加入个人工作台」。下次按 Ctrl + J 就能打开。",
                ),
            ],
            Self::Reuse => &[
                (
                    "切换窗口和指令栏",
                    "点窗口左上角的「指令栏」缩成悬浮栏，点「窗口模式」返回。Ctrl + Shift + B 也能切换。在透明桌面点「窗口」，回到窗口后点「桌面」，或按 Ctrl + Shift + D 往返。",
                ),
                (
                    "保留原来的记录",
                    "按 Ctrl + Shift + H 搜索历史，打开原页面。可追加本地备注，记下好用的提示词、步骤或结论。按 Ctrl + Shift + J 从快捷菜单打开常用页。",
                ),
                (
                    "只复用结构",
                    "按 Ctrl + Shift + S 将符合条件的页面另存为本机插件。原记录留在原页。静态文字、图表与选项会保留，分享前请核对。",
                ),
                (
                    "分开处理不同任务",
                    "Ctrl + Shift + N 新建标签，Ctrl + Tab 切换，Ctrl + W 关闭，Ctrl + Shift + T 恢复。重启后从历史找回已保存的页面。",
                ),
                (
                    "找回隐藏的卡片",
                    "卡片下方可折叠或拖动。按 Ctrl + Shift + L 查看隐藏的卡片、调整顺序或归位。Ctrl + B 打开侧栏，查看对话和本机记录。",
                ),
            ],
            Self::Troubleshooting => &[
                (
                    "没法点击，或者窗口不见了",
                    "Ctrl + Alt + X 切换鼠标穿透，Ctrl + Alt + 空格隐藏或唤回。若热键冲突，请检查其他实例。可用 start-workspace.cmd 打开分栏工作台。",
                ),
                (
                    "有些修改没生效",
                    "打开对话查看校验提示，点「修复本轮」再请求一次。历史页先选回原模型，按需附上表单或页面结构。整页重做可说「重新设计本页」。",
                ),
                (
                    "选择了模型却没有结果",
                    "先检查终端里能否运行并登录 CLI，或核对 API 地址、模型 ID 和密钥权限。Esc 可中断当前生成。请勿在问题报告里粘贴密钥或私人数据。",
                ),
                (
                    "担心丢失本机数据",
                    "在「…」中备份本地历史库，另存个人插件和背景图片。SQLite 数据库和备份默认未加密。升级和恢复方法见随包手册。",
                ),
            ],
            Self::License => &[
                (
                    "Convo · 个人对话工作台",
                    "Copyright © 2026 Convo contributors. 本程序按 GNU AGPL 第 3 版授权，可依照协议使用、修改和再分发，不提供担保。",
                ),
                (
                    "对应源码与第三方材料",
                    "发行包内含 Convo-source.zip、LICENSE 和 THIRD-PARTY-NOTICES.txt。依赖和图标适用各自的许可。以下是项目的完整许可正文。",
                ),
            ],
        }
    }
}

impl View {
    pub(super) fn open_manual(&mut self, win: &Window, cx: &mut Context<Self>) {
        let manual = std::env::current_exe().ok().and_then(|file| {
            let directory = file.parent()?;
            let portable = directory.join("使用手册.html");
            let source = directory.join("../../使用手册.html");
            if portable.is_file() {
                Some(portable)
            } else if directory.parent()?.ends_with("target") && source.is_file() {
                source.canonicalize().ok()
            } else {
                None
            }
        });
        if let Some(path) = manual
            && let Ok(url) = reqwest::Url::from_file_path(path)
        {
            cx.open_url(url.as_str());
        } else {
            self.toast(
                "找不到使用手册.html，请解压完整发行包或查看 docs/MANUAL.md",
                false,
                win,
                cx,
            );
        }
    }

    pub(super) fn help_window(&self, topic: Topic, win: &Window, cx: &Context<Self>) -> Div {
        let area = win.viewport_size();
        let narrow = area.width < px(485.);
        let mut tabs = row().gap(px(6.)).flex_wrap().flex_shrink_0();
        for (index, (option, title)) in [
            (Topic::Start, "快速上手"),
            (Topic::Reuse, "日常复用"),
            (Topic::Troubleshooting, "常见问题"),
            (Topic::License, "开源协议"),
        ]
        .into_iter()
        .enumerate()
        {
            let style = if topic == option {
                Button::Primary
            } else {
                Button::Soft
            };
            let tab = button(("help-topic", index), "", title, style)
                .h(px(31.))
                .px(px(if narrow { 6. } else { 12. }))
                .text_size(px(13.));
            tabs = tabs.child(self.command(tab, Cmd::Help(option), cx));
        }
        let mut body = column()
            .id("help-text")
            .flex_1()
            .min_h_0()
            .gap(px(17.))
            .pr(px(11.))
            .overflow_y_scroll()
            .track_scroll(&self.help_scroll);
        for (heading, detail) in topic.entries() {
            body = body.child(
                column()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .child(strong(*heading, 15., INK))
                    .child(text(*detail, 14., 0x465771)),
            );
        }
        if topic == Topic::License {
            for paragraph in include_str!("../../LICENSE").split("\n\n") {
                body = body.child(
                    text(paragraph.to_owned(), 12.5, INK)
                        .font_family(MONO)
                        .flex_shrink_0(),
                );
            }
        }
        let close = self.command(
            self.hint(
                button("help-dismiss", "x", "", Button::Subtle),
                "关闭帮助 · Esc",
            ),
            Cmd::Dismiss,
            cx,
        );
        let open = self.command(
            button("manual", "arrow-up-right", "完整手册", Button::Soft),
            Cmd::OpenManual,
            cx,
        );
        let frame = surface()
            .id("help-window")
            .relative()
            .track_focus(&self.modal_focus)
            .tab_stop(false)
            .focus_trap("help-trap", &self.modal_focus)
            .occlude()
            .rounded(px(18.))
            .shadow(depth(4))
            .w((area.width - px(24.)).min(px(646.)))
            .h((area.height - px(24.)).min(px(579.)))
            .gap(px(16.))
            .p(px(if narrow { 13. } else { 24. }))
            .children(self.shell.hit_area(18.))
            .child(
                row()
                    .gap(px(10.))
                    .flex_shrink_0()
                    .child(logo())
                    .child(
                        column()
                            .flex_1()
                            .child(strong("Convo 使用帮助", 19., INK))
                            .child(text(
                                if narrow {
                                    "聊一次，反复用"
                                } else {
                                    "Chat once. Reuse always    /    聊一次，反复用"
                                },
                                12.5,
                                MUTED,
                            )),
                    )
                    .child(close),
            )
            .child(tabs)
            .child(body.vertical_scrollbar(&self.help_scroll))
            .child(
                row()
                    .flex_shrink_0()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        text(
                            format!(
                                "Convo {}  ·  {}",
                                env!("CARGO_PKG_VERSION"),
                                env!("CARGO_PKG_LICENSE")
                            ),
                            12.,
                            MUTED,
                        )
                        .min_w_0()
                        .truncate(),
                    )
                    .child(gap())
                    .child(open),
            );
        fill_box()
            .absolute()
            .inset_0()
            .occlude()
            .when(self.shell.desktop.is_none(), |backdrop| {
                backdrop.bg(rgba(0x12223e68))
            })
            .child(frame)
    }
}
