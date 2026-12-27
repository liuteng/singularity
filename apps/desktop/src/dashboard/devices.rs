use super::*;

fn permission_column() -> Div {
    row()
        .w(relative(0.31))
        .min_w(px(188.))
        .flex_shrink_0()
        .gap_3()
}

fn outgoing_column() -> Div {
    permission_column()
        .min_w(px(201.))
        .border_l_1()
        .border_color(rgb(LINE))
        .pl_3()
}

fn permission(granted: bool) -> Div {
    let (label, fg, bg) = if granted {
        ("已授权", 0x087456, 0xe6f7f0)
    } else {
        ("未授权", 0x657189, 0xf1f3f8)
    };
    row()
        .gap_1p5()
        .px_2()
        .py_1()
        .rounded_full()
        .bg(rgb(bg))
        .child(div().size(px(6.)).rounded_full().bg(rgb(fg)))
        .child(text(label, 12., fg).font_weight(FontWeight::MEDIUM))
}

impl Home {
    pub(crate) fn peer_table(&self, cx: &mut Context<Self>) -> Div {
        let all = self.state.granted.iter().any(|id| id == "*");
        let mut table = div().flex().flex_col().flex_shrink_0().child(
            row()
                .rounded_md()
                .bg(rgb(0xf6f8fc))
                .px_2()
                .h(px(36.))
                .child(text("设备", 13., DIM).flex_1())
                .child(permission_column().child(text("对方访问本机", 13., DIM)))
                .child(outgoing_column().child(text("本机访问对方", 13., DIM))),
        );
        for (i, peer) in self.state.peers.iter().enumerate() {
            let id = peer.id.clone();
            let granted = singularity_p2p::allowed(&self.state.granted, &id);
            let incoming = permission_column().child(permission(granted));
            let incoming = if all {
                incoming.child(dim("全站开放"))
            } else {
                incoming.child(button(
                    ("grant", i),
                    if granted {
                        "撤销访问"
                    } else {
                        "允许访问本机"
                    },
                    false,
                    move |v, c| {
                        if granted {
                            v.send(Cmd::Grant(id.clone(), false), c)
                        } else {
                            v.pending = Some((id.clone(), PeerAction::Grant));
                            c.notify()
                        }
                    },
                    cx,
                ))
            };
            let id = peer.id.clone();
            let outgoing = outgoing_column().child(permission(peer.access));
            let outgoing = if !peer.access {
                outgoing
            } else if id == self.state.target {
                outgoing.child(text("使用中", 13., BLUE))
            } else {
                outgoing.child(button(
                    ("select", i),
                    "使用此设备",
                    true,
                    move |v, c| {
                        v.pending = Some((id.clone(), PeerAction::Select));
                        c.notify()
                    },
                    cx,
                ))
            };
            let device = div()
                .flex_1()
                .min_w_0()
                .child(bold(peer.name.clone(), 14., INK).truncate())
                .child(text(short(&peer.id), 12., DIM).font_family(crate::platform::MONO));
            table = table.child(
                row()
                    .px_2()
                    .py_2p5()
                    .when(i > 0, |r| r.border_t_1().border_color(rgb(LINE)))
                    .child(device)
                    .child(incoming)
                    .child(outgoing),
            );
            if let Some((id, action)) = &self.pending
                && id == &peer.id
            {
                table = table.child(Self::confirm_peer(id.clone(), *action, cx));
            }
        }
        table
    }

    fn confirm_peer(id: String, action: PeerAction, cx: &mut Context<Self>) -> Div {
        let (hint, label) = match action {
            PeerAction::Grant => ("允许这台设备调用本机 Codex 并使用本机额度？", "确认授权"),
            PeerAction::Select => ("新请求和客户端重发的历史将发送到这台设备。", "确认切换"),
        };
        row()
            .bg(rgb(0xf6f8fc))
            .rounded_md()
            .p_2()
            .child(text(hint, 13., INK).flex_1())
            .child(button(
                "cancel",
                "取消",
                false,
                |v, c| {
                    v.pending = None;
                    c.notify()
                },
                cx,
            ))
            .child(button(
                "confirm",
                label,
                true,
                move |v, c| {
                    v.send(
                        match action {
                            PeerAction::Grant => Cmd::Grant(id.clone(), true),
                            PeerAction::Select => Cmd::Select(id.clone()),
                        },
                        c,
                    )
                },
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{PeerAction, State};

    #[test]
    fn authorizing_a_peer_and_using_it_are_independent() {
        let mut state = State {
            connected: true,
            peers: vec![singularity_p2p::Device {
                id: "peer".into(),
                name: "A".into(),
                access: false,
            }],
            ..State::default()
        };
        for incoming in [false, true] {
            state.granted = if incoming {
                vec!["peer".into()]
            } else {
                vec![]
            };
            for outgoing in [false, true] {
                state.peers[0].access = outgoing;
                assert_eq!(PeerAction::Grant.available(&state, "peer"), !incoming);
                assert_eq!(PeerAction::Select.available(&state, "peer"), outgoing);
            }
        }
        state.granted = vec!["*".into()];
        assert!(!PeerAction::Grant.available(&state, "peer"));
        state.target = "peer".into();
        assert!(!PeerAction::Select.available(&state, "peer"));
        state.peers.clear();
        assert!(!PeerAction::Grant.available(&state, "peer"));
        assert!(!PeerAction::Select.available(&state, "peer"));
    }
}
