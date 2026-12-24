use bevy_ecs::entity::Entity;
use bevy_math::DVec3;
use mcrs_minecraft_engine_bus::PacketPayload;
use mcrs_minecraft_engine_entity::{EquipmentCommandsExt, Transform};
use mcrs_minecraft_engine_entity_data::CustomName;
use mcrs_minecraft_engine_entity_motion::still_body;
use mcrs_minecraft_engine_item::{ItemCommandsExt, StackCommandsExt};
use mcrs_minecraft_engine_player_state::player_network_id;
use mcrs_minecraft_entity_key::EntityUuid;
use mcrs_minecraft_entity_kind::kind::ArmorStand;
use mcrs_minecraft_entity_type_key::entity_type_keys::EntityType;
use mcrs_minecraft_entity_visual::Equipment;
use mcrs_minecraft_item_equipment::EquipmentSlot;
use mcrs_minecraft_item_registries::registry_names::RegistryNames;
use mcrs_minecraft_item_stack::ItemStack;
use mcrs_minecraft_item_stack_wire::WireStack;
use mcrs_minecraft_motion_state::OrientationState;
use mcrs_minecraft_protocol::Bounded;
use mcrs_minecraft_protocol::uuid::Uuid;
use mcrs_minecraft_protocol_clientbound::clientbound::{
    ClientboundAddEntity, ClientboundSetEquipment,
};
use mcrs_minecraft_protocol_clientbound::table::game_clientbound::ClientboundGamePacket;
use mcrs_minecraft_protocol_field::entity::MetaDataValue;
use mcrs_minecraft_protocol_serverbound::serverbound::{
    ClientCommandAction, ServerboundChatCommand, ServerboundClientCommand,
    ServerboundSetCarriedItem,
};
use mcrs_minecraft_registry_fixtures::{test_item_table, test_registries};

use mcrs_minecraft_item::Text;
use mcrs_minecraft_registries::Named;
use mcrs_minecraft_server::{VanillaDeathDropsPlugin, VanillaEntityAttributesPlugin};
use mcrs_minecraft_text::Text as WireText;
use mcrs_minecraft_vanilla_respawn::VanillaRespawnPlugin;

use crate::host_app::{PlayServer, decoded, label_of};
use crate::mob::mob_replication::mob_entities;
use crate::packet_viewer::PacketViewer;
use crate::player::swing::{
    confirm_move, join_pair, saved_stack, start_swing_server, start_swing_server_with,
    step_and_collect,
};

const HEAD_INDEX: u16 = 39;

fn wire(stack: &ItemStack) -> WireStack {
    let table = test_item_table();
    let names = RegistryNames::new(test_registries(), &table);
    WireStack::write(Some(stack.as_template()), &names).unwrap()
}

type Sent = Vec<(i32, Vec<(EquipmentSlot, WireStack)>)>;

fn sent(packets: &[PacketPayload]) -> Sent {
    decoded::<ClientboundSetEquipment>(packets)
        .into_iter()
        .map(|packet| (packet.entity_id.0, packet.slots))
        .collect()
}

fn added(packets: &[PacketPayload]) -> Vec<(i32, EntityType)> {
    decoded::<ClientboundAddEntity>(packets)
        .into_iter()
        .map(|packet| (packet.id.0, packet.kind))
        .collect()
}

fn put(server: &mut PlayServer, player: Entity, slot: u16, stack: &ItemStack) {
    let world = server.world();
    world
        .commands()
        .spawn_stack(stack.clone())
        .put_at(player, slot);
    world.flush();
}

fn run(server: &mut PlayServer, anchor: Entity, command: &str) {
    server.queue(
        anchor,
        &ServerboundChatCommand {
            command: Bounded(command),
        },
    );
}

#[test]
fn pld_eqp_003_004_viewers_see_the_equipment_of_a_player_and_of_a_plugin_entity() {
    let mut server = start_swing_server(&[("minecraft:overworld", "minecraft:overworld")]);
    let pair = join_pair(&mut server);
    let viewers = [pair.alice, pair.bob];
    let alice = player_network_id(server.session_of(pair.alice).unwrap());
    let table = test_item_table();
    let sword = saved_stack(&table, r#"{id:"minecraft:stick"}"#);
    let head = saved_stack(
        &table,
        r#"{id:"minecraft:player_head",components:{"minecraft:profile":{name:"Steve"}}}"#,
    );

    for (stack, slot) in [(&sword, 0), (&head, HEAD_INDEX)] {
        put(&mut server, pair.alice_entity, slot, stack);
    }
    let packets = step_and_collect(&mut server, &viewers, 2);
    let worn = vec![
        (EquipmentSlot::MainHand, wire(&sword)),
        (EquipmentSlot::Head, wire(&head)),
    ];
    assert_eq!(sent(&packets[1]), [(alice, worn)]);
    assert_eq!(
        sent(&packets[0]),
        [],
        "PLD-EQP-004: the player itself gets no packet"
    );

    server.queue(pair.alice, &ServerboundSetCarriedItem { slot: 1 });
    let packets = step_and_collect(&mut server, &viewers, 2);
    assert_eq!(
        sent(&packets[1]),
        [(alice, vec![(EquipmentSlot::MainHand, WireStack::EMPTY)])],
        "PLD-EQP-002: the main hand is the selected hotbar slot"
    );

    let mut equipment = Equipment::default();
    equipment.set(EquipmentSlot::MainHand, Some(sword.as_template().clone()));
    server.world().spawn((
        ArmorStand,
        still_body(
            EntityUuid::from_u128(9),
            DVec3::new(2.5, 64.0, 0.5),
            OrientationState::default(),
        ),
        equipment,
    ));
    let packets = step_and_collect(&mut server, &viewers, 2);
    let stand = sent(&packets[0]);
    assert_eq!(sent(&packets[1]), stand);
    let [(stand, slots)] = &stand[..] else {
        panic!("one set_equipment for the armor stand, got {stand:?}");
    };
    assert_eq!(slots, &[(EquipmentSlot::MainHand, wire(&sword))]);

    let (_, packets) = server.join(Uuid::from_u128(303), "Charlie");
    let mut late = sent(&packets);
    late.sort_unstable_by_key(|(id, _)| *id);
    let mut expected = vec![
        (alice, vec![(EquipmentSlot::Head, wire(&head))]),
        (*stand, vec![(EquipmentSlot::MainHand, wire(&sword))]),
    ];
    expected.sort_unstable_by_key(|(id, _)| *id);
    assert_eq!(late, expected, "PLD-EQP-003: a later viewer");
}

#[test]
fn pld_eqp_003_008_viewers_see_the_bow_that_a_plugin_gives_to_a_skeleton() {
    let mut server = start_swing_server(&[("minecraft:overworld", "minecraft:overworld")]);
    let pair = join_pair(&mut server);
    let viewers = [pair.alice, pair.bob];
    run(
        &mut server,
        pair.alice,
        "summon minecraft:skeleton 4 64 4 {}",
    );
    let packets = step_and_collect(&mut server, &viewers, 3);
    let skeleton = mob_entities(&mut server).remove(0);
    assert_eq!(skeleton.entity_type, EntityType::Skeleton);
    let id = skeleton.id.0 as i32;
    for packets in &packets {
        assert_eq!(added(packets), [(id, EntityType::Skeleton)]);
        assert_eq!(sent(packets), [], "TRK-DATA-013: its hands are empty");
    }

    let bow = saved_stack(&test_item_table(), r#"{id:"minecraft:bow"}"#);
    let world = server.world();
    world
        .commands()
        .entity(skeleton.entity)
        .set_equipment_slot(EquipmentSlot::MainHand, Some(bow.as_template().clone()));
    world.flush();
    let armed = [(id, vec![(EquipmentSlot::MainHand, wire(&bow))])];
    for packets in step_and_collect(&mut server, &viewers, 3) {
        assert_eq!(sent(&packets), armed, "PLD-EQP-008: the change, once");
    }

    let (_, packets) = server.join(Uuid::from_u128(303), "Charlie");
    assert!(added(&packets).contains(&(id, EntityType::Skeleton)));
    assert_eq!(sent(&packets), armed, "PLD-EQP-003: a later viewer");
}

#[test]
fn pld_eqp_003_007_the_equipment_follows_a_death_a_respawn_a_move_and_a_new_dimension() {
    let dimensions = [
        ("minecraft:overworld", "minecraft:overworld"),
        ("minecraft:the_nether", "minecraft:the_nether"),
    ];
    let mut server = start_swing_server_with(&dimensions, |app| {
        app.add_plugins((
            VanillaEntityAttributesPlugin,
            VanillaDeathDropsPlugin,
            VanillaRespawnPlugin::default(),
        ));
    });
    let pair = join_pair(&mut server);
    let alice = player_network_id(server.session_of(pair.alice).unwrap());
    let helmet = saved_stack(&test_item_table(), r#"{id:"minecraft:iron_helmet"}"#);
    let on_head = |stack| [(alice, vec![(EquipmentSlot::Head, stack)])];

    put(&mut server, pair.alice_entity, HEAD_INDEX, &helmet);
    let packets = step_and_collect(&mut server, &[pair.bob], 2);
    assert_eq!(sent(&packets[0]), on_head(wire(&helmet)));

    run(&mut server, pair.alice, "kill @s");
    let packets = step_and_collect(&mut server, &[pair.bob], 3);
    assert_eq!(
        sent(&packets[0]),
        on_head(WireStack::EMPTY),
        "PLD-EQP-007: the drops empty the slot"
    );

    server.queue(
        pair.alice,
        &ServerboundClientCommand {
            action: ClientCommandAction::PerformRespawn,
        },
    );
    let packets = step_and_collect(&mut server, &[pair.bob], 3);
    assert_eq!(sent(&packets[0]), [], "the respawned player wears nothing");
    let player = server.player(pair.alice);
    put(&mut server, player, HEAD_INDEX, &helmet);
    let packets = step_and_collect(&mut server, &[pair.bob], 2);
    assert_eq!(sent(&packets[0]), on_head(wire(&helmet)));

    let dim = server.dim;
    let across_a_tile =
        server.world().get::<Transform>(player).unwrap().translation + DVec3::new(-32.0, 0.0, 0.0);
    confirm_move(&mut server, pair.alice, dim, across_a_tile);
    let world = server.world();
    world
        .commands()
        .entity(player)
        .set_equipment_slot(EquipmentSlot::Body, Some(helmet.as_template().clone()));
    world.flush();
    let packets = step_and_collect(&mut server, &[pair.bob], 2);
    assert_eq!(
        sent(&packets[0]),
        [(alice, vec![(EquipmentSlot::Body, wire(&helmet))])],
        "a viewer keeps the entity in the next tile"
    );

    let nether = label_of(&server.app, "minecraft:the_nether");
    let (viewer, _) = server.join_in(nether, Uuid::from_u128(404), "Nether");
    run(
        &mut server,
        pair.alice,
        "execute in minecraft:the_nether run tp @s 8 64 8",
    );
    let packets = step_and_collect(&mut server, &[viewer], 6);
    assert_eq!(
        sent(&packets[0]),
        on_head(wire(&helmet)),
        "the inventory dresses the player of the new dimension"
    );
}

#[derive(Debug, PartialEq)]
enum Shown {
    Added,
    Named(Option<Text<Named>>),
    Wears(Vec<(EquipmentSlot, WireStack)>),
}

fn shown_of(packets: Vec<PacketPayload>, id: i32) -> Vec<Shown> {
    let mut shown = Vec::new();
    PacketViewer::new().receive(packets, |packet| match packet {
        ClientboundGamePacket::ClientboundAddEntity(add) if add.id.0 == id => {
            shown.push(Shown::Added);
        }
        ClientboundGamePacket::ClientboundSetEntityData(data) if data.entity_id.0 == id => {
            shown.extend(
                data.metadata
                    .0
                    .iter()
                    .filter_map(|entry| match &entry.value {
                        MetaDataValue::OptionalText(name) => Some(Shown::Named(name.clone())),
                        _ => None,
                    }),
            );
        }
        ClientboundGamePacket::ClientboundSetEquipment(worn) if worn.entity_id.0 == id => {
            shown.push(Shown::Wears(worn.slots));
        }
        _ => {}
    });
    shown
}

#[test]
fn trk_data_005_pld_eqp_003_a_name_and_a_helmet_of_one_mob_change_in_one_tick() {
    let mut server = start_swing_server(&[("minecraft:overworld", "minecraft:overworld")]);
    let pair = join_pair(&mut server);
    let table = test_item_table();
    let [iron, gold] = ["iron", "golden"]
        .map(|kind| saved_stack(&table, &format!(r#"{{id:"minecraft:{kind}_helmet"}}"#)));
    run(
        &mut server,
        pair.alice,
        "summon minecraft:zombified_piglin 4 64 4 {CustomName:\"Bob\"}",
    );
    step_and_collect(&mut server, &[pair.bob], 2);
    let mob = mob_entities(&mut server).remove(0);
    let id = mob.id.0 as i32;

    for (name, helmet) in [("Ann", &iron), ("Eve", &gold)] {
        let world = server.world();
        world
            .commands()
            .entity(mob.entity)
            .insert(CustomName(Some(WireText::text(name))))
            .set_equipment_slot(EquipmentSlot::Head, Some(helmet.as_template().clone()));
        world.flush();
        let packets = step_and_collect(&mut server, &[pair.bob], 3).remove(0);
        assert_eq!(
            shown_of(packets, id),
            [
                Shown::Wears(vec![(EquipmentSlot::Head, wire(helmet))]),
                Shown::Named(Some(Text::text(name))),
            ],
            "{name}: each change goes once, the equipment first (PLD-EQP-004)"
        );
    }

    let (_, packets) = server.join(Uuid::from_u128(303), "Charlie");
    assert_eq!(
        shown_of(packets, id),
        [
            Shown::Added,
            Shown::Named(Some(Text::text("Eve"))),
            Shown::Wears(vec![(EquipmentSlot::Head, wire(&gold))]),
        ],
        "a later viewer gets both in the spawn bundle"
    );
}
