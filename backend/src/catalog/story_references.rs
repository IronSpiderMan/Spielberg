use rusqlite::Connection;
use serde_json::Value;

pub(super) const ADDITIONAL_USAGE: &str = "
    UNION ALL SELECT c.video_media_id,'clip',c.id,c.title,e.id,e.title,'当前视频'
        FROM clips c JOIN episodes e ON e.id=c.episode_id
        WHERE c.video_media_id IS NOT NULL AND NOT EXISTS(
            SELECT 1 FROM clip_videos v WHERE v.clip_id=c.id AND v.media_id=c.video_media_id)
    UNION ALL SELECT s.video_media_id,'scene',s.id,s.title,e.id,e.title,'当前视频'
        FROM scenes s JOIN episodes e ON e.id=s.episode_id
        WHERE s.video_media_id IS NOT NULL AND NOT EXISTS(
            SELECT 1 FROM scene_videos v WHERE v.scene_id=s.id AND v.media_id=s.video_media_id)
    UNION ALL SELECT DISTINCT CAST(j.value AS INTEGER),'clip',c.id,c.title,e.id,e.title,'片段参考图'
        FROM clip_options o JOIN clips c ON c.id=o.clip_id JOIN episodes e ON e.id=c.episode_id
        JOIN json_each(CASE
            WHEN NOT json_valid(o.value) THEN '[]'
            WHEN json_type(o.value,'$.reference_media_ids')='array' THEN '[]'
            WHEN json_type(o.value,'$.image_media_ids')='array' AND json_array_length(o.value,'$.image_media_ids')>0
                THEN json_extract(o.value,'$.image_media_ids')
            ELSE json_array(json_extract(o.value,'$.image_media_id')) END) j
        WHERE CAST(j.value AS INTEGER)>0 AND CAST(j.value AS INTEGER) IS NOT c.reference_media_id
    UNION ALL SELECT DISTINCT CAST(r.value AS INTEGER),'episode',e.id,e.title || ' / ' || COALESCE(json_extract(b.value,'$.title'),'分镜'),e.id,e.title,'分镜参考图'
        FROM episodes e JOIN json_each(CASE WHEN json_valid(e.storyboard) THEN e.storyboard ELSE 'null' END,'$.clips') b
        JOIN json_each(CASE WHEN b.type='object' THEN b.value ELSE '{}' END,'$.plan.reference_media_ids') r
        WHERE b.type='object' AND CAST(r.value AS INTEGER)>0
    UNION ALL SELECT DISTINCT CAST(r.value AS INTEGER),'episode',e.id,e.title || ' / ' || COALESCE(json_extract(b.value,'$.title'),'分镜'),e.id,e.title,'分镜补图源'
        FROM episodes e JOIN json_each(CASE WHEN json_valid(e.storyboard) THEN e.storyboard ELSE 'null' END,'$.clips') b
        JOIN json_each(CASE WHEN b.type='object' THEN b.value ELSE '{}' END,'$.plan.image_tasks') t
        JOIN json_each(CASE WHEN t.type='object' THEN t.value ELSE '{}' END,'$.source_media_ids') r
        WHERE b.type='object' AND CAST(r.value AS INTEGER)>0
    UNION ALL SELECT DISTINCT CAST(json_extract(CASE WHEN t.type='object' THEN t.value ELSE '{}' END,'$.media_id') AS INTEGER),
        'episode',e.id,e.title || ' / ' || COALESCE(json_extract(b.value,'$.title'),'分镜'),e.id,e.title,'分镜补图素材'
        FROM episodes e JOIN json_each(CASE WHEN json_valid(e.storyboard) THEN e.storyboard ELSE 'null' END,'$.clips') b
        JOIN json_each(CASE WHEN b.type='object' THEN b.value ELSE '{}' END,'$.plan.image_tasks') t
        WHERE b.type='object' AND CAST(json_extract(CASE WHEN t.type='object' THEN t.value ELSE '{}' END,'$.media_id') AS INTEGER)>0";

pub(super) fn detach(c: &Connection, id: i64) -> Result<(), String> {
    for statement in [
        "UPDATE assets SET design_media_id=NULL WHERE design_media_id=?1",
        "DELETE FROM asset_media WHERE media_id=?1",
        "DELETE FROM role_audio WHERE media_id=?1",
        "UPDATE episodes SET cover_media_id=CASE WHEN cover_media_id=?1 THEN NULL ELSE cover_media_id END,
            final_video_media_id=CASE WHEN final_video_media_id=?1 THEN NULL ELSE final_video_media_id END
            WHERE ?1 IN (cover_media_id,final_video_media_id)",
        "UPDATE clips SET first_media_id=CASE WHEN first_media_id=?1 THEN NULL ELSE first_media_id END,
            last_media_id=CASE WHEN last_media_id=?1 THEN NULL ELSE last_media_id END,
            reference_media_id=CASE WHEN reference_media_id=?1 THEN NULL ELSE reference_media_id END,
            video_media_id=CASE WHEN video_media_id=?1 THEN NULL ELSE video_media_id END
            WHERE ?1 IN (first_media_id,last_media_id,reference_media_id,video_media_id)",
        "UPDATE scenes SET video_media_id=NULL WHERE video_media_id=?1",
        "DELETE FROM clip_videos WHERE media_id=?1",
        "DELETE FROM scene_videos WHERE media_id=?1",
    ] {
        c.execute(statement, [id]).map_err(|error| error.to_string())?;
    }

    rewrite_json(
        c,
        "clip_options",
        "clip_id",
        "value",
        id,
        detach_clip_options,
    )?;
    rewrite_json(c, "scenes", "id", "reference_media_ids", id, detach_list)?;
    rewrite_json(
        c,
        "scenes",
        "id",
        "reference_audio_media_ids",
        id,
        detach_list,
    )?;
    rewrite_json(
        c,
        "scenes",
        "id",
        "generation_options",
        id,
        |options, id| {
            detach_fields(
                options,
                &["first_media_id", "last_media_id"],
                &["reference_video_media_ids"],
                id,
            )
        },
    )?;
    rewrite_json(c, "episodes", "id", "storyboard", id, detach_storyboard)
}

fn rewrite_json(
    c: &Connection,
    table: &str,
    key: &str,
    column: &str,
    id: i64,
    detach: impl Fn(&mut Value, i64) -> bool,
) -> Result<(), String> {
    // The candidate filter is deliberately broad. Only known fields are changed after decoding.
    let rows = {
        let mut query = c
            .prepare(&format!(
                "SELECT {key},{column} FROM {table} WHERE instr({column},CAST(? AS TEXT))>0"
            ))
            .map_err(|error| error.to_string())?;
        let rows = query
            .query_map([id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| error.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    };
    let mut update = c
        .prepare(&format!("UPDATE {table} SET {column}=? WHERE {key}=?"))
        .map_err(|error| error.to_string())?;
    for (row_id, raw) in rows {
        // Old clip option rows may contain non-JSON values. Readers already ignore them.
        if let Ok(mut value) = serde_json::from_str::<Value>(&raw) {
            if detach(&mut value, id) {
                update
                    .execute((value.to_string(), row_id))
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    Ok(())
}

fn matches_id(value: &Value, id: i64) -> bool {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        == Some(id)
}

fn detach_list(value: &mut Value, id: i64) -> bool {
    if let Some(items) = value.as_array_mut() {
        let previous_size = items.len();
        items.retain(|item| !matches_id(item, id));
        previous_size != items.len()
    } else if matches_id(value, id) {
        *value = Value::Array(Vec::new());
        true
    } else {
        false
    }
}

fn detach_fields(value: &mut Value, singles: &[&str], lists: &[&str], id: i64) -> bool {
    let mut changed = false;
    for field in singles {
        if let Some(item) = value.get_mut(*field).filter(|item| matches_id(item, id)) {
            // A null scene frame explicitly clears the override without inheriting another clip's frame.
            *item = Value::Null;
            changed = true;
        }
    }
    for field in lists {
        if let Some(items) = value.get_mut(*field) {
            changed |= detach_list(items, id);
        }
    }
    changed
}

fn detach_clip_options(options: &mut Value, id: i64) -> bool {
    let active_alias = !options["reference_media_ids"].is_array()
        && (options["image_media_ids"]
            .as_array()
            .is_some_and(|ids| !ids.is_empty())
            || matches_id(&options["image_media_id"], id));
    let changed = detach_fields(
        options,
        &["first_media_id", "last_media_id", "image_media_id"],
        &[
            "reference_media_ids",
            "image_media_ids",
            "reference_video_media_ids",
            "reference_audio_media_ids",
            "exclude_shared_reference_media_ids",
            "exclude_shared_reference_video_media_ids",
            "exclude_shared_reference_audio_media_ids",
        ],
        id,
    );
    // An exhausted legacy list must not suddenly fall back to its previously shadowed scalar or clip field.
    if changed
        && active_alias
        && options["image_media_ids"]
            .as_array()
            .is_none_or(Vec::is_empty)
    {
        options["reference_media_ids"] = Value::Array(Vec::new());
    }
    changed
}

fn detach_storyboard(value: &mut Value, id: i64) -> bool {
    let Some(clips) = value.get_mut("clips").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut changed = false;
    for clip in clips {
        let Some(plan) = clip.get_mut("plan") else {
            continue;
        };
        let task_count = plan["image_tasks"].as_array().map_or(0, Vec::len);
        if let Some(refs) = plan.get_mut("reference_media_ids") {
            let mut new_number = 0;
            let positions = refs.as_array().map(|refs| {
                refs.iter()
                    .map(|reference| {
                        (!matches_id(reference, id)).then(|| {
                            new_number += 1;
                            new_number
                        })
                    })
                    .collect::<Vec<_>>()
            });
            if detach_list(refs, id) {
                changed = true;
                if let (Some(mut positions), Some(prompt)) = (positions, plan["prompt"].as_str()) {
                    // Supplement tasks keep their order, but follow the now shorter reference list.
                    positions.extend((1..=task_count).map(|index| Some(new_number + index)));
                    plan["prompt"] = Value::String(remap_picture_numbers(prompt, &positions));
                }
            }
        }
        if let Some(tasks) = plan.get_mut("image_tasks").and_then(Value::as_array_mut) {
            for task in tasks {
                changed |= detach_fields(task, &["media_id"], &["source_media_ids"], id);
            }
        }
    }
    changed
}

fn remap_picture_numbers(prompt: &str, positions: &[Option<usize>]) -> String {
    const TOKEN: &str = "<Picture ";
    let mut parts = prompt.split(TOKEN);
    let mut result = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let tagged = part.split_once('>').and_then(|(index, rest)| {
            let position = index.parse::<usize>().ok()?.checked_sub(1)?;
            Some((positions.get(position)?, rest))
        });
        if let Some((position, rest)) = tagged {
            if let Some(number) = position {
                result.push_str(&format!("{TOKEN}{number}>"));
            } else {
                result.push_str("（参考图已删除）");
            }
            result.push_str(rest);
        } else {
            result.push_str(TOKEN);
            result.push_str(part);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::migrate(&c).unwrap();
        c.execute_batch("INSERT INTO media(id,name,path,kind,created_at) VALUES
            (1,'remove','/fixture/remove','image','1'),(2,'keep','/fixture/keep','image','1');
            INSERT INTO assets(id,name,design_media_id,created_at) VALUES(1,'Asset',1,'1');
            INSERT OR IGNORE INTO asset_media(asset_id,media_id,name) VALUES(1,1,'remove'),(1,2,'keep');
            INSERT INTO role_audio(role_id,media_id,name) VALUES(1,1,'remove'),(1,2,'keep');
            INSERT INTO episodes(id,title,sort_order,created_at,cover_media_id,final_video_media_id) VALUES(1,'Episode',0,'1',1,1);
            INSERT INTO scenes(id,episode_id,title,created_at,video_media_id,reference_media_ids,reference_audio_media_ids,generation_options)
                VALUES(1,1,'Scene','1',1,'[1,2,1]','[\"1\",2]','{\"first_media_id\":1,\"last_media_id\":2,\"reference_video_media_ids\":[1,2],\"duration\":6}');
            INSERT INTO clips(id,episode_id,scene_id,title,sort_order,created_at,video_media_id,first_media_id,last_media_id,reference_media_id,prompt)
                VALUES(1,1,1,'Clip',0,'1',1,1,2,1,'Keep written text');
            INSERT INTO clip_videos VALUES (1,1),(1,2);
            INSERT INTO scene_videos VALUES (1,1),(1,2);
            INSERT INTO clip_options VALUES(1,'{\"reference_media_ids\":[1,2],\"reference_video_media_ids\":[1,2],\"reference_audio_media_ids\":[\"1\",2],\"exclude_shared_reference_media_ids\":[1,2],\"duration\":1}');").unwrap();
        c
    }

    #[test]
    fn detaches_story_relationships_without_changing_other_fields() {
        let c = fixture();
        detach(&c, 1).unwrap();
        assert!(crate::catalog::usages(&c, 1).unwrap().is_empty());
        for table in ["asset_media", "role_audio", "clip_videos", "scene_videos"] {
            assert_eq!(
                c.query_row(&format!("SELECT media_id FROM {table}"), [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                2
            );
        }
        let clip = crate::rest::get_clip(&c, 1).unwrap();
        for field in ["video_media_id", "first_media_id", "reference_media_id"] {
            assert!(clip[field].is_null());
        }
        assert_eq!(clip["last_media_id"], 2);
        assert_eq!(clip["prompt"], "Keep written text");
        assert_eq!(
            clip["generation_options"],
            json!({
                "reference_media_ids":[2], "reference_video_media_ids":[2],
                "reference_audio_media_ids":[2],"exclude_shared_reference_media_ids":[2],"duration":1,
            })
        );
        let scene = crate::rest::get_scene(&c, 1).unwrap();
        assert!(scene["video_media_id"].is_null());
        assert_eq!(scene["reference_media_ids"], json!([2]));
        assert_eq!(scene["reference_audio_media_ids"], json!([2]));
        assert_eq!(
            scene["generation_options"],
            json!({
                "first_media_id":null,"last_media_id":2,"reference_video_media_ids":[2],"duration":6,
            })
        );
    }

    #[test]
    fn usage_includes_legacy_and_storyboard_bindings_and_detach_preserves_picture_order() {
        let c = fixture();
        c.execute_batch(
            "DELETE FROM clip_videos WHERE media_id=1;
            DELETE FROM scene_videos WHERE media_id=1;
            UPDATE clips SET reference_media_id=NULL;
            UPDATE clip_options SET value='{\"image_media_ids\":[1,1],\"image_media_id\":2}';",
        )
        .unwrap();
        let board = json!({"source_script":"Keep the story","clips":[{
            "title":"Shot", "duration":3, "shots":[{"description":"Keep the shot"}],
            "plan":{"reference_media_ids":[1,2],
                "image_tasks":[{"media_id":1,"source_media_ids":[1,2],"prompt":"Keep the task"}],
                "prompt":"Hero <Picture 1> beside <Picture 2> at <Picture 3>."}
        }]});
        c.execute("UPDATE episodes SET storyboard=?", [board.to_string()])
            .unwrap();
        let uses = crate::catalog::usages(&c, 1).unwrap();
        for (kind, purpose) in [
            ("clip", "当前视频"),
            ("scene", "当前视频"),
            ("clip", "片段参考图"),
            ("episode", "分镜参考图"),
            ("episode", "分镜补图源"),
            ("episode", "分镜补图素材"),
        ] {
            assert_eq!(
                uses.iter()
                    .filter(|entry| entry["kind"] == kind && entry["purpose"] == purpose)
                    .count(),
                1
            );
        }

        detach(&c, 1).unwrap();
        assert!(crate::catalog::usages(&c, 1).unwrap().is_empty());
        let options = crate::rest::get_clip(&c, 1).unwrap()["generation_options"].clone();
        assert_eq!(
            options,
            json!({"image_media_ids":[],"image_media_id":2,"reference_media_ids":[]})
        );
        let board = crate::storyboard::load(&c, 1).unwrap();
        assert_eq!(board["source_script"], "Keep the story");
        assert_eq!(
            board["clips"][0]["shots"][0]["description"],
            "Keep the shot"
        );
        assert_eq!(
            board["clips"][0]["plan"],
            json!({"reference_media_ids":[2],
                "image_tasks":[{"media_id":null,"source_media_ids":[2],"prompt":"Keep the task"}],
                "prompt":"Hero （参考图已删除） beside <Picture 1> at <Picture 2>."
            })
        );
    }
}
