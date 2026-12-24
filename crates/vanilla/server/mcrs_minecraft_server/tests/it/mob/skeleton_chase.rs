use bevy_app::App;
use mcrs_minecraft_engine_dimension::AddDimensionPlugins;
use mcrs_minecraft_engine_mob_ai::{MobAiPlugin, MobAiState};
use mcrs_minecraft_entity_data_key::damage_type_tag_keys::PANIC_CAUSES;
use mcrs_minecraft_entity_type_key::entity_type_keys::EntityType;
use mcrs_minecraft_mob_ai::{AiRules, GoalWorld, MobAi, PlayerRows, Turn};
use mcrs_minecraft_mob_view::{Intents, PathIntent, PathOrder, PathTarget, Progress};
use mcrs_voxel::BlockPos;
use std::borrow::Cow;

use crate::mob::mob_ai::{run, start_with};
use crate::mob::mob_replication::mob_entities;

static RULES: AiRules = AiRules {
    idle_reset_range: 0.0,
    path_costs: Cow::Borrowed(&[]),
};

#[derive(Clone, Default)]
struct Chase {
    heard: Vec<Progress>,
}

impl MobAi for Chase {
    fn rules(&self) -> &AiRules {
        &RULES
    }

    fn evaluate<W, P>(&mut self, turn: &Turn<'_, W, P>, intents: &mut Intents)
    where
        W: GoalWorld + ?Sized,
        P: PlayerRows + ?Sized,
    {
        let progress = turn.view.path;
        if self.heard.last() != Some(&progress) {
            self.heard.push(progress);
        }
        if progress == Progress::Idle
            && let Some(player) = turn.players.players().next()
        {
            intents.path = Some(PathIntent::Navigate(PathOrder {
                target: PathTarget::Entity(player.key),
                reach: 1,
                length: Some(48),
                speed_modifier: 1.0,
            }));
        }
    }
}

fn chase(entity_type: EntityType) -> Option<Chase> {
    (entity_type == EntityType::Skeleton).then(Chase::default)
}

fn add_chase(app: &mut App) {
    app.add_dimension_plugin(MobAiPlugin::new(chase, PANIC_CAUSES));
}

#[test]
fn ord_002_a_skeleton_of_a_plugin_walks_around_a_wall_to_a_player() {
    let (mut server, operator) = start_with(add_chase);
    run(
        &mut server,
        operator,
        "fill 8 64 4 8 66 12 minecraft:stone_bricks",
    );
    run(&mut server, operator, "tp op 12.5 64 8.5");
    server.ticks(operator, 2);
    run(
        &mut server,
        operator,
        "summon minecraft:skeleton 4.5 64 8.5 {PersistenceRequired:1b}",
    );
    let mut visited = Vec::new();
    for _ in 0..400 {
        server.ticks(operator, 1);
        let skeletons = mob_entities(&mut server);
        assert_eq!(skeletons.len(), 1, "one skeleton stays in the world");
        assert_eq!(skeletons[0].entity_type, EntityType::Skeleton);
        let at = BlockPos::from(skeletons[0].body.position);
        if visited.last() != Some(&at) {
            visited.push(at);
        }
        let world = server.world();
        let heard = world
            .query::<&MobAiState<Chase>>()
            .single(world)
            .map(|ai| ai.0.heard.clone())
            .unwrap();
        if heard.last() == Some(&Progress::Arrived) {
            assert_eq!(
                heard,
                [Progress::Idle, Progress::Running, Progress::Arrived]
            );
            break;
        }
    }
    let end = visited.last().copied().unwrap();
    assert!(
        end.manhattan_distance(*BlockPos::new(12, 64, 8)) <= 2,
        "the skeleton comes to the player: {visited:?}"
    );
    assert!(
        visited
            .iter()
            .any(|at| at.x == 8 && !(4..=12).contains(&at.z)),
        "the skeleton passes an end of the wall: {visited:?}"
    );
}
