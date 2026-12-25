#include "ufbx_internal.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

static void review_import_set_error(review_import_error *out_error, const char *message);

/* The extras capture (ufbx_extras.c) reports through the same error type. */
void review_import_set_error_message(review_import_error *out_error, const char *message)
{
    review_import_set_error(out_error, message);
}

static void review_import_set_error(review_import_error *out_error, const char *message)
{
    size_t length;
    if (!out_error) {
        return;
    }

    out_error->message[0] = '\0';
    if (!message) {
        return;
    }

    /* Truncating memcpy rather than strncpy: the same bounded copy without the
       deprecated call, and the same shape `export_bridge.c` uses. */
    length = strlen(message);
    if (length >= sizeof(out_error->message)) {
        length = sizeof(out_error->message) - 1;
    }
    memcpy(out_error->message, message, length);
    out_error->message[length] = '\0';
}

/* `a * b` with explicit overflow rejection, for the allocation-size and buffer
   arithmetic below (a plain multiply before malloc defeats calloc's own
   overflow check). Returns 1 and leaves `*out` untouched on overflow. */
static int review_import_mul_overflows(size_t a, size_t b, size_t *out)
{
    if (a != 0 && b > SIZE_MAX / a) {
        return 1;
    }
    *out = a * b;
    return 0;
}

static char *review_import_dup_string_len(const char *data, size_t length)
{
    char *result;
    if (length == SIZE_MAX) {
        return NULL;
    }
    result = (char*)malloc(length + 1);
    if (!result) {
        return NULL;
    }

    if (length > 0) {
        memcpy(result, data, length);
    }
    result[length] = '\0';
    return result;
}

static char *review_import_dup_ufbx_string(ufbx_string str)
{
    if (!str.data || str.length == 0) {
        return review_import_dup_string_len("", 0);
    }
    return review_import_dup_string_len(str.data, str.length);
}

static void review_import_free_materials(review_import_material *materials, size_t material_count)
{
    size_t index;
    if (!materials) {
        return;
    }
    for (index = 0; index < material_count; index++) {
        free(materials[index].name);
    }
    free(materials);
}

static void review_import_free_uv_set_names(char **names, size_t name_count)
{
    size_t index;
    if (!names) {
        return;
    }
    for (index = 0; index < name_count; index++) {
        free(names[index]);
    }
    free(names);
}

/* Replace the scene's UV-set name table with the names of `mesh`'s UV sets, in
   source order. Called for the mesh that defines a new `uv_set_count` so the
   stored names always match the channel count. Returns 1 on success, 0 on OOM
   (leaving any previous table freed). */
static int review_import_capture_uv_set_names(review_import_scene *scene, const ufbx_mesh *mesh)
{
    size_t count = mesh->uv_sets.count;
    char **names;
    size_t index;

    review_import_free_uv_set_names(scene->uv_set_names, scene->uv_set_name_count);
    scene->uv_set_names = NULL;
    scene->uv_set_name_count = 0;

    if (count == 0) {
        return 1;
    }

    names = (char**)calloc(count, sizeof(char*));
    if (!names) {
        return 0;
    }

    for (index = 0; index < count; index++) {
        names[index] = review_import_dup_ufbx_string(mesh->uv_sets.data[index].name);
        if (!names[index]) {
            review_import_free_uv_set_names(names, index);
            return 0;
        }
    }

    scene->uv_set_names = names;
    scene->uv_set_name_count = count;
    return 1;
}

static void review_import_free_nodes(review_import_node *nodes, size_t node_count)
{
    size_t index;
    if (!nodes) {
        return;
    }
    for (index = 0; index < node_count; index++) {
        free(nodes[index].name);
    }
    free(nodes);
}

void review_import_free_scene(review_import_scene *scene)
{
    if (!scene) {
        return;
    }

    free(scene->vertices);
    free(scene->indices);
    free(scene->faces);
    free(scene->tri_to_face);
    free(scene->uvs);
    review_import_free_materials(scene->materials, scene->material_count);
    review_import_free_uv_set_names(scene->uv_set_names, scene->uv_set_name_count);
    review_import_free_nodes(scene->nodes, scene->node_count);
    free(scene->tri_material);
    free(scene->tri_node);
    free(scene->corner_source_vertex);
    free(scene->skin_offsets);
    free(scene->skin_bones);
    free(scene->skin_weights);
    free(scene->skin_influence_cluster);
    if (scene->skin_clusters) {
        size_t index;
        for (index = 0; index < scene->skin_cluster_count; index++) {
            free(scene->skin_clusters[index].name);
        }
    }
    free(scene->skin_clusters);
    free(scene->skin_deformers);
    if (scene->morph_channels) {
        size_t index;
        for (index = 0; index < scene->morph_channel_count; index++) {
            free(scene->morph_channels[index].name);
        }
    }
    free(scene->morph_channels);
    free(scene->morph_keyframes);
    if (scene->morph_shapes) {
        size_t index;
        for (index = 0; index < scene->morph_shape_count; index++) {
            free(scene->morph_shapes[index].name);
        }
    }
    free(scene->morph_shapes);
    free(scene->morph_entries);
    if (scene->anim_stacks) {
        size_t index;
        for (index = 0; index < scene->anim_stack_count; index++) {
            free(scene->anim_stacks[index].name);
        }
    }
    free(scene->anim_stacks);
    free(scene->anim_node_tracks);
    free(scene->anim_vec3_keys);
    free(scene->anim_quat_keys);
    free(scene->anim_morph_tracks);
    free(scene->anim_scalar_keys);
    memset(scene, 0, sizeof(*scene));
}

/* Expand a ufbx affine matrix (4 columns of 3) into a column-major 4x4 with the
   implicit [0,0,0,1] bottom row — the layout `glam::Mat4::from_cols_array`
   reads. */
static void review_import_write_matrix(float out[16], const ufbx_matrix *matrix)
{
    size_t col;
    for (col = 0; col < 4; col++) {
        out[col * 4 + 0] = (float)matrix->cols[col].x;
        out[col * 4 + 1] = (float)matrix->cols[col].y;
        out[col * 4 + 2] = (float)matrix->cols[col].z;
        out[col * 4 + 3] = (col == 3) ? 1.0f : 0.0f;
    }
}

/* The double-precision twin of `review_import_write_matrix`, for the authored
   matrices a re-export writes back verbatim. */
static void review_import_write_matrix_d(double out[16], const ufbx_matrix *matrix)
{
    size_t col;
    for (col = 0; col < 4; col++) {
        out[col * 4 + 0] = matrix->cols[col].x;
        out[col * 4 + 1] = matrix->cols[col].y;
        out[col * 4 + 2] = matrix->cols[col].z;
        out[col * 4 + 3] = (col == 3) ? 1.0 : 0.0;
    }
}

static float review_import_length3(const float value[3])
{
    return (float)sqrt((double)value[0] * value[0] + (double)value[1] * value[1] + (double)value[2] * value[2]);
}

static void review_import_normalize3(float value[3], const float fallback[3])
{
    float length = review_import_length3(value);
    if (length <= 1e-8f) {
        value[0] = fallback[0];
        value[1] = fallback[1];
        value[2] = fallback[2];
        return;
    }

    value[0] /= length;
    value[1] /= length;
    value[2] /= length;
}

/* Bounds-checked ufbx vertex-attribute reads. The plain `ufbx_get_vertex_*`
   inline accessors guard with `ufbx_assert`, which compiles out under NDEBUG
   (i.e. in every release build) — a malformed face indexing past an attribute
   array would then read out of bounds. The `ufbx_catch_*` variants report the
   violation instead; a tripped read clears `*ok` and returns zero. */
static ufbx_vec2 review_import_get_vec2(const ufbx_vertex_vec2 *attr, size_t index, int *ok)
{
    ufbx_panic panic;
    panic.did_panic = false;
    {
        ufbx_vec2 value = ufbx_catch_get_vertex_vec2(&panic, attr, index);
        if (panic.did_panic) {
            *ok = 0;
            memset(&value, 0, sizeof(value));
        }
        return value;
    }
}

static ufbx_vec3 review_import_get_vec3(const ufbx_vertex_vec3 *attr, size_t index, int *ok)
{
    ufbx_panic panic;
    panic.did_panic = false;
    {
        ufbx_vec3 value = ufbx_catch_get_vertex_vec3(&panic, attr, index);
        if (panic.did_panic) {
            *ok = 0;
            memset(&value, 0, sizeof(value));
        }
        return value;
    }
}

static ufbx_vec4 review_import_get_vec4(const ufbx_vertex_vec4 *attr, size_t index, int *ok)
{
    ufbx_panic panic;
    panic.did_panic = false;
    {
        ufbx_vec4 value = ufbx_catch_get_vertex_vec4(&panic, attr, index);
        if (panic.did_panic) {
            *ok = 0;
            memset(&value, 0, sizeof(value));
        }
        return value;
    }
}

/* `value` when it is a number at all, else `fallback`. A material value is read
   straight from the file, and NaN slips through every `< 0` / `> 1` clamp. */
static float review_import_finite_or(double value, float fallback)
{
    return isfinite(value) ? (float)value : fallback;
}

/* Game-asset DCC color comes from the material's base/diffuse color, not a
   vertex-color layer. Prefer the PBR base color, fall back to the legacy FBX
   diffuse color, then to white. RGB only — the viewer renders meshes opaque.
   Returns the resolved color in *linear* space (the material table seeds a PBR
   uniform from it directly). */
static void review_import_material_base_color_linear(const ufbx_material *material, float out_color[3])
{
    out_color[0] = 1.0f;
    out_color[1] = 1.0f;
    out_color[2] = 1.0f;

    if (!material) {
        return;
    }

    if (material->pbr.base_color.has_value) {
        out_color[0] = review_import_finite_or(material->pbr.base_color.value_vec4.x, 1.0f);
        out_color[1] = review_import_finite_or(material->pbr.base_color.value_vec4.y, 1.0f);
        out_color[2] = review_import_finite_or(material->pbr.base_color.value_vec4.z, 1.0f);
    } else if (material->fbx.diffuse_color.has_value) {
        out_color[0] = review_import_finite_or(material->fbx.diffuse_color.value_vec4.x, 1.0f);
        out_color[1] = review_import_finite_or(material->fbx.diffuse_color.value_vec4.y, 1.0f);
        out_color[2] = review_import_finite_or(material->fbx.diffuse_color.value_vec4.z, 1.0f);
    }
}

/* Resolve the material's metalness in [0,1] from what the material actually
   declares, defaulting to 0 (dielectric) when it declares none.

   `pbr.metalness` is the only source. A classic Lambert/Phong has no metalness
   at all, and its `ReflectionFactor` must NOT be read as one: that slot is
   Phong reflectivity, which every DCC writes with a non-zero default nobody
   authored (Maya 0.5, the FBX SDK 1.0). Reading it made virtually every real
   game asset arrive half or fully metal -- stone, wood, bark, leaves, skin --
   which in the IBL path kills the diffuse term and turns the surface into a
   mirror of the environment: the "shiny metal" look no other viewer shows.
   ufbx does map `ReflectionFactor` onto metalness, but only for
   `UFBX_SHADER_BLENDER_PHONG`, where Blender genuinely writes it there; that
   lands in `pbr.metalness` below, so the one file kind it means something in is
   covered. Our exporter writes the viewer's metallic to `ReflectionFactor` too
   when it falls back to Phong (`export/materials.rs`), and that figure
   deliberately does not read back -- Phong cannot carry metalness, and guessing
   costs every other asset far more than it returns. */
static float review_import_material_metallic(const ufbx_material *material)
{
    float metallic = 0.0f;

    if (material && material->pbr.metalness.has_value) {
        metallic = review_import_finite_or(material->pbr.metalness.value_real, 0.0f);
    }

    if (metallic < 0.0f) {
        metallic = 0.0f;
    } else if (metallic > 1.0f) {
        metallic = 1.0f;
    }
    return metallic;
}

/* Resolve the material's emissive color (linear RGB) = emission_color scaled by
   emission_factor, defaulting to black when the material declares none. The
   factor alone goes to `out_factor`. */
static void review_import_material_emissive(const ufbx_material *material, float out_color[3], float *out_factor)
{
    float factor = 1.0f;

    out_color[0] = 0.0f;
    out_color[1] = 0.0f;
    out_color[2] = 0.0f;
    *out_factor = factor;

    if (!material) {
        return;
    }

    if (material->pbr.emission_factor.has_value) {
        factor = review_import_finite_or(material->pbr.emission_factor.value_real, 0.0f);
    }
    *out_factor = factor;

    if (material->pbr.emission_color.has_value) {
        out_color[0] = review_import_finite_or(material->pbr.emission_color.value_vec4.x, 0.0f) * factor;
        out_color[1] = review_import_finite_or(material->pbr.emission_color.value_vec4.y, 0.0f) * factor;
        out_color[2] = review_import_finite_or(material->pbr.emission_color.value_vec4.z, 0.0f) * factor;
    }
}

/* Resolve the material's smoothness (Unity-style glossiness) in [0,1]. ufbx
   normalizes shininess/glossiness models into `pbr.roughness`, mapping a
   glossiness authoring into `pbr.glossiness` as well, so prefer the explicit
   glossiness, fall back to `1 - roughness`, then to a neutral 0.5 when the
   material declares neither. */
static float review_import_material_smoothness(const ufbx_material *material)
{
    float smoothness = 0.5f;

    if (!material) {
        return smoothness;
    }

    if (material->pbr.glossiness.has_value) {
        smoothness = review_import_finite_or(material->pbr.glossiness.value_real, smoothness);
    } else if (material->pbr.roughness.has_value) {
        smoothness = 1.0f - review_import_finite_or(material->pbr.roughness.value_real, 1.0f - smoothness);
    }

    if (smoothness < 0.0f) {
        smoothness = 0.0f;
    } else if (smoothness > 1.0f) {
        smoothness = 1.0f;
    }
    return smoothness;
}

/* The file texture behind `texture`, or NULL. A layered or shader texture is
   a graph over file textures; ufbx lists the files it reads in
   `file_textures`, and the first is what the map shows at full weight in the
   common case of one image under a layer node. */
static const ufbx_texture *review_import_file_texture(const ufbx_texture *texture)
{
    if (!texture) {
        return NULL;
    }
    if (texture->type == UFBX_TEXTURE_FILE) {
        return texture;
    }
    if (texture->file_textures.count > 0) {
        return texture->file_textures.data[0];
    }
    return NULL;
}

/* The typed id of the file texture feeding the first of `maps` that has one,
   or -1. The typed id indexes `scene->textures`, which is the table the extras
   capture writes in the same order, so the Rust side resolves it there. */
static int32_t review_import_map_texture(const ufbx_scene *scene, const ufbx_material_map *first,
                                         const ufbx_material_map *second)
{
    const ufbx_material_map *candidates[2];
    size_t index;
    candidates[0] = first;
    candidates[1] = second;
    for (index = 0; index < 2; index++) {
        const ufbx_texture *texture = candidates[index] ? review_import_file_texture(candidates[index]->texture) : NULL;
        if (texture && texture->typed_id < scene->textures.count && texture->typed_id <= INT32_MAX) {
            return (int32_t)texture->typed_id;
        }
    }
    return -1;
}

/* Which texture feeds each map of `material`. ufbx has already resolved the
   shading model's own property names into `pbr`, so that is read first; the
   legacy `fbx` maps are the fallback for a classic Lambert/Phong whose PBR view
   left a slot empty. The bump map is kept apart from the normal map: game
   exports often put a tangent-space normal map in the Bump slot, but a real
   height map read as normals would be wrong, so the Rust side decides once it
   has seen the pixels.

   A classic material's roughness texture is really a gloss map. ufbx reads a
   Lambert/Phong's `ShininessExponent` into `pbr.roughness` (converting the
   *value* from a specular exponent), but the texture connected there is what
   Maya's cosine power and 3ds Max's Glossiness map export as: brighter is
   shinier. Bound as roughness it turned every such asset into polished
   plastic. Blender is the exception — its exporter writes the roughness
   texture into that same slot, as roughness — and ufbx says which tool wrote
   the file. */
static void review_import_material_maps(const ufbx_scene *scene, const ufbx_material *material,
                                        int32_t out_maps[REVIEW_IMPORT_MAP_COUNT])
{
    size_t index;
    int classic;
    int from_blender;
    int32_t roughness;
    for (index = 0; index < REVIEW_IMPORT_MAP_COUNT; index++) {
        out_maps[index] = -1;
    }
    if (!material) {
        return;
    }
    classic = material->shader_type == UFBX_SHADER_UNKNOWN || material->shader_type == UFBX_SHADER_FBX_LAMBERT ||
        material->shader_type == UFBX_SHADER_FBX_PHONG;
    from_blender = scene->metadata.exporter == UFBX_EXPORTER_BLENDER_BINARY ||
        scene->metadata.exporter == UFBX_EXPORTER_BLENDER_ASCII;
    out_maps[REVIEW_IMPORT_MAP_BASE_COLOR] =
        review_import_map_texture(scene, &material->pbr.base_color, &material->fbx.diffuse_color);
    out_maps[REVIEW_IMPORT_MAP_NORMAL] =
        review_import_map_texture(scene, &material->pbr.normal_map, &material->fbx.normal_map);
    out_maps[REVIEW_IMPORT_MAP_BUMP] = review_import_map_texture(scene, &material->fbx.bump, NULL);
    roughness = review_import_map_texture(scene, &material->pbr.roughness, NULL);
    out_maps[REVIEW_IMPORT_MAP_GLOSSINESS] = review_import_map_texture(scene, &material->pbr.glossiness, NULL);
    if (classic && !from_blender) {
        if (out_maps[REVIEW_IMPORT_MAP_GLOSSINESS] < 0) {
            out_maps[REVIEW_IMPORT_MAP_GLOSSINESS] = roughness;
        }
    } else {
        out_maps[REVIEW_IMPORT_MAP_ROUGHNESS] = roughness;
    }
    out_maps[REVIEW_IMPORT_MAP_METALNESS] = review_import_map_texture(scene, &material->pbr.metalness, NULL);
    out_maps[REVIEW_IMPORT_MAP_AMBIENT_OCCLUSION] =
        review_import_map_texture(scene, &material->pbr.ambient_occlusion, NULL);
    out_maps[REVIEW_IMPORT_MAP_EMISSION] =
        review_import_map_texture(scene, &material->pbr.emission_color, &material->fbx.emission_color);
    out_maps[REVIEW_IMPORT_MAP_OPACITY] =
        review_import_map_texture(scene, &material->pbr.opacity, &material->fbx.transparency_color);
}

/* The material slot for `material`, adding one the first time it is seen.

   Keyed on the ufbx material itself, not on its name. Two distinct materials
   routinely share a name (`lambert1`, `Material`), and merging them by name
   kept only the first one's properties and textures, so the export wrote the
   same material out for both and the second one's animated properties had no
   target. An unnamed material is shown as "Default" but stays its own slot. */
static uint32_t review_import_add_material(const ufbx_scene *source_scene, review_import_scene *scene,
                                           const ufbx_material *material)
{
    size_t index;
    const char *name_data = material ? material->name.data : NULL;
    size_t name_length = material ? material->name.length : 0;
    char *owned_name = NULL;

    if (!name_data || name_length == 0) {
        name_data = "Default";
        name_length = 7;
    }

    /* Consecutive faces almost always share a material, so the last slot is
       checked first; the scan behind it compares pointers only. */
    if (scene->material_count > 0 && scene->materials[scene->material_count - 1].source == material) {
        return (uint32_t)(scene->material_count - 1);
    }
    for (index = 0; index < scene->material_count; index++) {
        if (scene->materials[index].source == material) {
            return (uint32_t)index;
        }
    }

    /* New slots must stay addressable by a uint32_t tri_material entry below the
       UINT32_MAX no-material sentinel. */
    if (scene->material_count >= UINT32_MAX - 1) {
        return UINT32_MAX;
    }

    owned_name = review_import_dup_string_len(name_data, name_length);
    if (!owned_name) {
        return UINT32_MAX;
    }

    {
        size_t new_bytes;
        review_import_material *new_materials;
        review_import_material *slot;
        if (review_import_mul_overflows(scene->material_count + 1, sizeof(review_import_material), &new_bytes)) {
            free(owned_name);
            return UINT32_MAX;
        }
        new_materials = (review_import_material*)realloc(scene->materials, new_bytes);
        if (!new_materials) {
            free(owned_name);
            return UINT32_MAX;
        }

        scene->materials = new_materials;
        slot = &scene->materials[scene->material_count];
        slot->name = owned_name;
        /* Seed the editable material table's import defaults. */
        review_import_material_base_color_linear(material, slot->base_color);
        slot->smoothness = review_import_material_smoothness(material);
        slot->metallic = review_import_material_metallic(material);
        review_import_material_emissive(material, slot->emissive, &slot->emission_factor);
        review_import_material_maps(source_scene, material, slot->maps);
        slot->source = material;
        scene->material_count += 1;
    }

    return (uint32_t)(scene->material_count - 1);
}

/* The skin deformer this bridge reads for `mesh`, or NULL when the mesh isn't
   skinned. A mesh may carry several deformers (layered skins); we read the
   first, which is what every DCC writes for a normal single-skin character and
   what the viewer's bind-pose display needs. */
static const ufbx_skin_deformer *review_import_mesh_skin(const ufbx_mesh *mesh)
{
    if (!mesh || mesh->skin_deformers.count == 0) {
        return NULL;
    }
    return mesh->skin_deformers.data[0];
}

/* Count — and, when `out_bones` is non-NULL, emit — the valid skin influences of
   logical vertex `vertex`.

   This is the *single* definition of "valid influence" that the count and fill
   passes share (invariant 7's two-pass discipline): if they could disagree, the
   fill would either overrun its budget or leave calloc-zeroed phantom influences
   at the tail. An influence counts when its weight row is in range, its cluster
   index resolves, the cluster names a real bone node, and the weight itself is
   positive and finite. Anything else is skipped rather than failing the import —
   a single broken cluster shouldn't cost the artist the whole mesh.

   In emit mode `capacity` caps the writes, so even if the two passes somehow
   diverged the result is a reconcile error, never a heap overrun. Returns the
   number of influences counted (or emitted).

   `cluster_map` (emit mode only) maps the deformer's local cluster index to
   the global `skin_clusters` index the fill pass assigned this node's clusters
   — `UINT32_MAX` for a cluster with no bone node, which the predicate below
   skips anyway, so the two can never disagree about which influences exist. */
static size_t review_import_skin_influences(
    const ufbx_skin_deformer *deformer,
    size_t vertex,
    uint32_t *out_bones,
    float *out_weights,
    uint32_t *out_clusters,
    const uint32_t *cluster_map,
    size_t capacity
)
{
    ufbx_skin_vertex skin_vertex;
    size_t emitted = 0;
    size_t weight_index;

    if (!deformer || vertex >= deformer->vertices.count) {
        return 0;
    }

    skin_vertex = deformer->vertices.data[vertex];
    for (weight_index = 0; weight_index < skin_vertex.num_weights; weight_index++) {
        size_t global = (size_t)skin_vertex.weight_begin + weight_index;
        ufbx_skin_weight weight;
        const ufbx_skin_cluster *cluster;

        /* `ufbx_skin_deformer.vertices` is always in bounds, but the weight range
           it points at is only as trustworthy as the file. */
        if (global >= deformer->weights.count) {
            break;
        }
        weight = deformer->weights.data[global];
        if (weight.cluster_index >= deformer->clusters.count) {
            continue;
        }
        cluster = deformer->clusters.data[weight.cluster_index];
        if (!cluster || !cluster->bone_node) {
            continue;
        }
        /* `clean_skin_weights` drops negative / zero / NaN weights, but not an
           infinity. `> 0.0` is false for NaN, and the upper test rejects +inf,
           so what survives is always a finite positive weight — which is what
           `review_model::SkinData::validate` demands. */
        if (!(weight.weight > 0.0) || !(weight.weight < 1e30)) {
            continue;
        }
        if (out_bones) {
            if (emitted >= capacity) {
                break;
            }
            /* ufbx guarantees a node's typed_id is its index in `scene->nodes`,
               which is also its index in our own node table — so a skin influence
               and an Outliner row name the same bone with the same number. */
            out_bones[emitted] = cluster->bone_node->typed_id;
            out_weights[emitted] = (float)weight.weight;
            out_clusters[emitted] = cluster_map ? cluster_map[weight.cluster_index] : UINT32_MAX;
        }
        emitted++;
    }

    return emitted;
}

/* The number of clusters of `deformer` that resolve to a bone node — the
   clusters the fill pass publishes for one mesh node. */
static size_t review_import_deformer_cluster_count(const ufbx_skin_deformer *deformer)
{
    size_t count = 0;
    size_t index;
    if (!deformer) {
        return 0;
    }
    for (index = 0; index < deformer->clusters.count; index++) {
        const ufbx_skin_cluster *cluster = deformer->clusters.data[index];
        if (cluster && cluster->bone_node) {
            count++;
        }
    }
    return count;
}

/* The `review_import_skin_deformer::method` code for a ufbx skinning method. */
static uint32_t review_import_skinning_method_code(ufbx_skinning_method method)
{
    switch (method) {
    case UFBX_SKINNING_METHOD_LINEAR:            return 0;
    case UFBX_SKINNING_METHOD_RIGID:             return 1;
    case UFBX_SKINNING_METHOD_DUAL_QUATERNION:   return 2;
    case UFBX_SKINNING_METHOD_BLENDED_DQ_LINEAR: return 3;
    default:                                     return 0;
    }
}

/* The count pass's totals, reconciled against the fill pass's actual offsets
   before the counts are published (a drifted fill would otherwise leave
   calloc-zeroed phantom triangles at the tail of every per-triangle array). */
typedef struct review_import_totals {
    /* Per-corner expanded vertex count (one entry per face corner). */
    size_t corners;
    size_t faces;
    size_t triangles;
    /* Source DCC logical vertex count (sum of each mesh's num_vertices). */
    size_t source_vertices;
    /* Total valid (bone, weight) skin influences across every logical vertex. */
    size_t skin_influences;
    /* Total bone-resolving clusters over every skinned mesh node, and the
       number of skinned mesh nodes. */
    size_t skin_clusters;
    size_t skin_deformers;
} review_import_totals;

/* Count pass: walk every mesh-bearing node, total the corners / faces /
   triangles the fill pass will produce, resolve the UV-set count (+ names), and
   record the source-DCC vertex stat. Returns 1 on success, 0 with `out_error`
   set. */
static int review_import_count_pass(
    const ufbx_scene *scene,
    review_import_scene *out_scene,
    review_import_totals *totals,
    review_import_error *out_error
)
{
    size_t node_index;

    for (node_index = 0; node_index < scene->nodes.count; node_index++) {
        ufbx_node *node = scene->nodes.data[node_index];
        ufbx_mesh *mesh = node ? node->mesh : NULL;
        const ufbx_skin_deformer *deformer;
        size_t face_index;
        size_t vertex_index;

        if (!mesh || !mesh->vertex_position.exists) {
            continue;
        }

        if (mesh->uv_sets.count > out_scene->uv_set_count) {
            out_scene->uv_set_count = (uint32_t)mesh->uv_sets.count;
            /* Capture the names from the mesh that defines the channel count, so
               the dropdown lists every set in source-file order. */
            if (!review_import_capture_uv_set_names(out_scene, mesh)) {
                review_import_set_error(out_error, "out of memory while recording UV set names");
                return 0;
            }
        } else if (mesh->vertex_uv.exists && out_scene->uv_set_count == 0) {
            out_scene->uv_set_count = 1;
        }

        /* The faithful Verts stat (invariant 5): the mesh's logical vertex
           count as authored, not the per-corner expansion below. An instanced
           mesh counts once per node, matching the geometry fill. */
        totals->source_vertices += mesh->num_vertices;
        /* `corner_source_vertex` entries are uint32_t and index this numbering,
           so bound it the same way the corner/face counts are bounded below. */
        if (totals->source_vertices > UINT32_MAX) {
            review_import_set_error(out_error, "FBX mesh exceeds the 32-bit vertex index limit");
            return 0;
        }

        /* Skin influences, counted through the same predicate the fill pass
           emits with, so the two can never disagree. */
        deformer = review_import_mesh_skin(mesh);
        if (deformer) {
            for (vertex_index = 0; vertex_index < mesh->num_vertices; vertex_index++) {
                totals->skin_influences +=
                    review_import_skin_influences(deformer, vertex_index, NULL, NULL, NULL, NULL, 0);
            }
            totals->skin_clusters += review_import_deformer_cluster_count(deformer);
            totals->skin_deformers += 1;
            /* CSR row starts are uint32_t offsets into this array, and each
               influence's cluster reference is uint32_t too. */
            if (totals->skin_influences > UINT32_MAX || totals->skin_clusters > UINT32_MAX) {
                review_import_set_error(out_error, "FBX skin exceeds the 32-bit influence limit");
                return 0;
            }
        }

        for (face_index = 0; face_index < mesh->faces.count; face_index++) {
            ufbx_face face = mesh->faces.data[face_index];
            totals->corners += face.num_indices;
            totals->faces += 1;
            if (face.num_indices >= 3) {
                totals->triangles += face.num_indices - 2;
            }
            /* Corner indices are stored as uint32_t (`indices`,
               `faces[].first_index`), and face indices as uint32_t
               (`tri_to_face`) — reject a scene that exceeds them rather than
               silently truncating. Checked inside the loop so the running sums
               can never wrap. */
            if (totals->corners > UINT32_MAX || totals->faces > UINT32_MAX) {
                review_import_set_error(out_error, "FBX mesh exceeds the 32-bit vertex index limit");
                return 0;
            }
        }
    }

    return 1;
}

/* Allocate every output array from the count-pass totals, with explicit
   overflow-checked size arithmetic, and publish the counts. Returns 1 on
   success, 0 with `out_error` set (partial allocations are freed by the
   caller's `review_import_free_scene`). */
static int review_import_alloc_geometry(
    review_import_scene *out_scene,
    const review_import_totals *totals,
    review_import_error *out_error
)
{
    size_t index_count;

    if (review_import_mul_overflows(totals->triangles, 3, &index_count)) {
        review_import_set_error(out_error, "FBX mesh is too large to import");
        return 0;
    }

    /* A skeleton-only file has no mesh, so every count here can be zero, and
       `calloc(0, ...)` may return NULL, which the check below would read as out
       of memory. Each buffer therefore gets at least one element; the counts
       stored below stay the true ones, so Rust still sees empty slices. */
    out_scene->vertices = (review_import_vertex*)calloc(
        totals->corners > 0 ? totals->corners : 1, sizeof(review_import_vertex));
    out_scene->indices = (uint32_t*)calloc(index_count > 0 ? index_count : 1, sizeof(uint32_t));
    out_scene->faces = (review_import_face*)calloc(
        totals->faces > 0 ? totals->faces : 1, sizeof(review_import_face));
    out_scene->tri_to_face = (uint32_t*)calloc(
        totals->triangles > 0 ? totals->triangles : 1, sizeof(uint32_t));
    out_scene->tri_material = (uint32_t*)calloc(
        totals->triangles > 0 ? totals->triangles : 1, sizeof(uint32_t));
    out_scene->tri_node = (uint32_t*)calloc(
        totals->triangles > 0 ? totals->triangles : 1, sizeof(uint32_t));
    if (!out_scene->vertices || !out_scene->indices || !out_scene->faces ||
        !out_scene->tri_to_face || !out_scene->tri_material || !out_scene->tri_node) {
        review_import_set_error(out_error, "out of memory while allocating imported mesh");
        return 0;
    }

    out_scene->vertex_count = totals->corners;
    out_scene->index_count = index_count;
    out_scene->face_count = totals->faces;
    out_scene->tri_to_face_count = totals->triangles;
    out_scene->tri_material_count = totals->triangles;
    out_scene->tri_node_count = totals->triangles;
    out_scene->source_vertex_count = totals->source_vertices;

    /* The corner -> logical-vertex map is allocated for every model, skinned or
       not: it is 4 bytes per render vertex, and having it unconditionally keeps
       the fill pass free of a "is this scene skinned" branch. */
    out_scene->corner_source_vertex = (uint32_t*)calloc(
        totals->corners > 0 ? totals->corners : 1, sizeof(uint32_t));
    if (!out_scene->corner_source_vertex) {
        review_import_set_error(out_error, "out of memory while allocating imported mesh");
        return 0;
    }
    out_scene->corner_source_vertex_count = totals->corners;

    /* Skin weights, in CSR form over the logical vertices. Unskinned scenes
       allocate nothing and marshal to `skin: None`. */
    if (totals->skin_influences > 0) {
        out_scene->skin_offsets = (uint32_t*)calloc(totals->source_vertices + 1, sizeof(uint32_t));
        out_scene->skin_bones = (uint32_t*)calloc(totals->skin_influences, sizeof(uint32_t));
        out_scene->skin_weights = (float*)calloc(totals->skin_influences, sizeof(float));
        out_scene->skin_influence_cluster = (uint32_t*)calloc(totals->skin_influences, sizeof(uint32_t));
        /* Every influence names a cluster with a bone node, so a scene with
           influences always has at least one cluster and one deformer. */
        out_scene->skin_clusters = (review_import_skin_cluster*)calloc(
            totals->skin_clusters > 0 ? totals->skin_clusters : 1, sizeof(review_import_skin_cluster));
        out_scene->skin_deformers = (review_import_skin_deformer*)calloc(
            totals->skin_deformers > 0 ? totals->skin_deformers : 1, sizeof(review_import_skin_deformer));
        if (!out_scene->skin_offsets || !out_scene->skin_bones || !out_scene->skin_weights ||
            !out_scene->skin_influence_cluster || !out_scene->skin_clusters ||
            !out_scene->skin_deformers) {
            review_import_set_error(out_error, "out of memory while allocating skin weights");
            return 0;
        }
        out_scene->skin_offset_count = totals->source_vertices + 1;
        out_scene->skin_influence_count = totals->skin_influences;
        out_scene->skin_cluster_count = totals->skin_clusters;
        out_scene->skin_deformer_count = totals->skin_deformers;
    }

    /* Only multi-set models need separate per-channel UV storage; single-set
       models keep using review_import_vertex::uv (channel 0). */
    if (out_scene->uv_set_count > 1) {
        size_t uv_value_count;
        if (review_import_mul_overflows(totals->corners, (size_t)out_scene->uv_set_count, &uv_value_count) ||
            review_import_mul_overflows(uv_value_count, 2, &uv_value_count)) {
            review_import_set_error(out_error, "FBX UV channels are too large to import");
            return 0;
        }
        out_scene->uvs = (float*)calloc(uv_value_count, sizeof(float));
        if (!out_scene->uvs) {
            review_import_set_error(out_error, "out of memory while allocating UV channels");
            return 0;
        }
        out_scene->uv_value_count = uv_value_count;
    }

    return 1;
}

/* The handedness a tangent layer without a bitangent layer gets: +1 in the
   geometry's own space, which is -1 in the baked world space when the node's
   transform mirrors (a negative determinant flips which way `normal x tangent`
   points relative to the surface it was authored on). */
static float review_import_unauthored_handedness(const ufbx_matrix *geometry_to_world)
{
    return review_import_mirrors(geometry_to_world) ? -1.0f : 1.0f;
}

/* Fill one expanded corner vertex (position / normal / uv / tangent /
   vertex-color, plus the multi-set UV channels) from mesh attribute index
   `mesh_index`. Returns 1 on success, 0 when the face references out-of-range
   attribute data (a malformed file).

   Normals ride `normal_matrix` (the inverse transpose of the node's linear map,
   from `ufbx_matrix_for_normals`); tangents and bitangents are directions *along*
   the surface, so they ride the same linear map the positions do. That is the
   map that keeps a tangent pointing along the UV direction it was authored
   along under a non-uniform scale, and it keeps an orthogonal authored basis
   orthogonal: `(L t) . (L^-T n) = t . n`. `unauthored_handedness` is
   `review_import_unauthored_handedness` of the node. */
static int review_import_fill_vertex(
    review_import_scene *out_scene,
    const ufbx_mesh *mesh,
    const ufbx_matrix *geometry_to_world,
    const ufbx_matrix *normal_matrix,
    float unauthored_handedness,
    size_t mesh_index,
    size_t vertex_offset
)
{
    int ok = 1;
    review_import_vertex *dst = &out_scene->vertices[vertex_offset];
    ufbx_vec3 position = ufbx_transform_position(
        geometry_to_world,
        review_import_get_vec3(&mesh->vertex_position, mesh_index, &ok)
    );
    ufbx_vec3 normal = mesh->vertex_normal.exists
        ? ufbx_transform_direction(normal_matrix, review_import_get_vec3(&mesh->vertex_normal, mesh_index, &ok))
        : ufbx_zero_vec3;
    ufbx_vec2 uv = mesh->vertex_uv.exists
        ? review_import_get_vec2(&mesh->vertex_uv, mesh_index, &ok)
        : ufbx_zero_vec2;
    ufbx_vec3 tangent = mesh->vertex_tangent.exists
        ? ufbx_transform_direction(geometry_to_world, review_import_get_vec3(&mesh->vertex_tangent, mesh_index, &ok))
        : ufbx_zero_vec3;
    ufbx_vec4 vertex_color;
    const float fallback_normal[3] = { 0.0f, 1.0f, 0.0f };
    const float fallback_tangent[3] = { 1.0f, 0.0f, 0.0f };

    /* Mesh vertex-color attribute (the DCC color set), kept separate
       from the baked material base color above. Stored as authored
       (no sRGB re-encode): the renderer treats RGB as gamma-space and
       round-trips it, so the displayed color matches the file. */
    if (mesh->vertex_color.exists) {
        vertex_color = review_import_get_vec4(&mesh->vertex_color, mesh_index, &ok);
    } else {
        vertex_color.x = 1.0;
        vertex_color.y = 1.0;
        vertex_color.z = 1.0;
        vertex_color.w = 1.0;
    }

    dst->position[0] = (float)position.x;
    dst->position[1] = (float)position.y;
    dst->position[2] = (float)position.z;

    dst->normal[0] = (float)normal.x;
    dst->normal[1] = (float)normal.y;
    dst->normal[2] = (float)normal.z;
    review_import_normalize3(dst->normal, fallback_normal);

    dst->uv[0] = (float)uv.x;
    dst->uv[1] = (float)uv.y;

    dst->tangent[0] = (float)tangent.x;
    dst->tangent[1] = (float)tangent.y;
    dst->tangent[2] = (float)tangent.z;
    if (mesh->vertex_tangent.exists) {
        review_import_normalize3(dst->tangent, fallback_tangent);
        /* Handedness: the sign of the authored bitangent against the
           right-handed `normal × tangent`, both in the baked world space the
           renderer reads them in, so a mirrored UV island keeps its authored
           basis and a re-export writes the same binormal back. Without a
           bitangent layer the basis is right-handed in the geometry's own
           space, which a mirroring node turns left-handed in world space. */
        dst->tangent[3] = unauthored_handedness;
        if (mesh->vertex_bitangent.exists) {
            ufbx_vec3 bitangent = ufbx_transform_direction(
                geometry_to_world, review_import_get_vec3(&mesh->vertex_bitangent, mesh_index, &ok));
            float cross[3];
            cross[0] = dst->normal[1] * dst->tangent[2] - dst->normal[2] * dst->tangent[1];
            cross[1] = dst->normal[2] * dst->tangent[0] - dst->normal[0] * dst->tangent[2];
            cross[2] = dst->normal[0] * dst->tangent[1] - dst->normal[1] * dst->tangent[0];
            dst->tangent[3] =
                cross[0] * bitangent.x + cross[1] * bitangent.y + cross[2] * bitangent.z < 0.0 ? -1.0f : 1.0f;
        }
    } else {
        /* No tangent layer in the file: leave a zero tangent (skip the
           constant fallback) so the Rust importer detects it and
           synthesizes a real per-vertex tangent basis from the UVs +
           normals. A constant placeholder tangent yields a garbage TBN
           and smeared normal-mapped shading. */
        dst->tangent[0] = 0.0f;
        dst->tangent[1] = 0.0f;
        dst->tangent[2] = 0.0f;
        dst->tangent[3] = 0.0f;
    }

    dst->vertex_color[0] = (float)vertex_color.x;
    dst->vertex_color[1] = (float)vertex_color.y;
    dst->vertex_color[2] = (float)vertex_color.z;
    dst->vertex_color[3] = (float)vertex_color.w;

    if (out_scene->uvs) {
        uint32_t channel;
        for (channel = 0; channel < out_scene->uv_set_count; channel++) {
            float channel_u = 0.0f;
            float channel_v = 0.0f;
            size_t base = ((size_t)channel * out_scene->vertex_count + vertex_offset) * 2;

            if (channel < mesh->uv_sets.count) {
                ufbx_uv_set uv_set = mesh->uv_sets.data[channel];
                if (uv_set.vertex_uv.exists) {
                    ufbx_vec2 set_uv = review_import_get_vec2(&uv_set.vertex_uv, mesh_index, &ok);
                    channel_u = (float)set_uv.x;
                    channel_v = (float)set_uv.y;
                }
            }

            out_scene->uvs[base + 0] = channel_u;
            out_scene->uvs[base + 1] = channel_v;
        }
    }

    return ok;
}

/* Fill pass: expand every mesh-bearing node's faces into the flat output
   arrays sized by the count pass, then reconcile the actual offsets against
   the counted totals so a drifted triangulation can never publish phantom
   zeroed triangles. Returns 1 on success, 0 with `out_error` set. */
static int review_import_fill_pass(
    const ufbx_scene *scene,
    review_import_scene *out_scene,
    const review_import_totals *totals,
    review_import_error *out_error
)
{
    size_t node_index;
    size_t vertex_offset = 0;
    size_t face_offset = 0;
    size_t index_offset = 0;
    size_t tri_offset = 0;
    /* Start of this node's block in the global logical-vertex numbering, grown
       by `mesh->num_vertices` per mesh-bearing node in exactly the order the
       count pass accumulated `source_vertices`. An instanced mesh therefore gets
       one distinct block per instancing node, matching the geometry. */
    size_t logical_base = 0;

    for (node_index = 0; node_index < scene->nodes.count; node_index++) {
        ufbx_node *node = scene->nodes.data[node_index];
        ufbx_mesh *mesh = node ? node->mesh : NULL;
        ufbx_matrix normal_matrix;
        float unauthored_handedness;
        int mirrored;
        uint32_t *triangle_buffer = NULL;
        size_t triangle_buffer_size = 0;
        size_t triangle_buffer_bytes = 0;
        size_t face_index;

        if (!mesh || !mesh->vertex_position.exists) {
            continue;
        }

        normal_matrix = ufbx_matrix_for_normals(&node->geometry_to_world);
        unauthored_handedness = review_import_unauthored_handedness(&node->geometry_to_world);
        mirrored = review_import_mirrors(&node->geometry_to_world);
        if (review_import_mul_overflows(mesh->max_face_triangles > 0 ? mesh->max_face_triangles : 1, 3, &triangle_buffer_size) ||
            review_import_mul_overflows(triangle_buffer_size, sizeof(uint32_t), &triangle_buffer_bytes)) {
            review_import_set_error(out_error, "FBX face is too large to triangulate");
            return 0;
        }
        triangle_buffer = (uint32_t*)malloc(triangle_buffer_bytes);
        if (!triangle_buffer) {
            review_import_set_error(out_error, "out of memory while triangulating imported mesh");
            return 0;
        }

        for (face_index = 0; face_index < mesh->faces.count; face_index++) {
            ufbx_face face = mesh->faces.data[face_index];
            size_t local_face_first_vertex = vertex_offset;
            size_t corner_index;
            ufbx_material *face_material_ptr = NULL;

            if (mesh->face_material.count > face_index) {
                uint32_t face_material = mesh->face_material.data[face_index];
                if (face_material < node->materials.count) {
                    face_material_ptr = node->materials.data[face_material];
                } else if (face_material < mesh->materials.count) {
                    face_material_ptr = mesh->materials.data[face_material];
                }
                /* A slot matching neither list stays NULL and imports as the
                   UINT32_MAX no-material sentinel. */
            }

            out_scene->faces[face_offset].first_index = (uint32_t)local_face_first_vertex;
            out_scene->faces[face_offset].index_count = face.num_indices;

            for (corner_index = 0; corner_index < face.num_indices; corner_index++) {
                size_t mesh_index = (size_t)face.index_begin +
                    review_import_turned(face.num_indices, corner_index, mirrored);
                uint32_t logical_vertex;
                if (!review_import_fill_vertex(
                        out_scene, mesh, &node->geometry_to_world, &normal_matrix,
                        unauthored_handedness, mesh_index, vertex_offset)) {
                    review_import_set_error(out_error, "malformed FBX: face references out-of-range vertex data");
                    free(triangle_buffer);
                    return 0;
                }
                /* Project this expanded corner back onto the logical vertex it
                   came from — the index skin weights are stored against. */
                if (mesh_index >= mesh->vertex_indices.count) {
                    review_import_set_error(out_error, "malformed FBX: face references out-of-range vertex data");
                    free(triangle_buffer);
                    return 0;
                }
                logical_vertex = mesh->vertex_indices.data[mesh_index];
                if (logical_vertex >= mesh->num_vertices) {
                    review_import_set_error(out_error, "malformed FBX: face references out-of-range vertex data");
                    free(triangle_buffer);
                    return 0;
                }
                out_scene->corner_source_vertex[vertex_offset] =
                    (uint32_t)(logical_base + logical_vertex);
                vertex_offset += 1;
            }

            if (face.num_indices >= 3) {
                uint32_t triangle_count = ufbx_triangulate_face(
                    triangle_buffer,
                    triangle_buffer_size,
                    mesh,
                    face
                );
                uint32_t triangle_index;
                uint32_t material_slot = UINT32_MAX;

                /* The count pass budgeted exactly `num_indices - 2` triangles
                   for this face; a short return (ufbx refuses a face whose
                   index range is out of the mesh's bounds) must fail the import
                   here, not leave zeroed phantom triangles in the tail. */
                if (triangle_count != face.num_indices - 2) {
                    review_import_set_error(out_error, "malformed FBX: face triangulation drifted from the counted total");
                    free(triangle_buffer);
                    return 0;
                }

                /* Resolve the material slot first so each triangle can record it
                   into the parallel `tri_material` array below. */
                if (face_material_ptr) {
                    material_slot = review_import_add_material(scene, out_scene, face_material_ptr);
                    if (material_slot == UINT32_MAX) {
                        review_import_set_error(out_error, "out of memory while recording FBX materials");
                        free(triangle_buffer);
                        return 0;
                    }
                }

                /* The triangulation names the face's corners as the file orders
                   them: each is read where the face's own turning put it, and
                   the triangle is turned with it. */
                for (triangle_index = 0; triangle_index < triangle_count; triangle_index++) {
                    for (corner_index = 0; corner_index < 3; corner_index++) {
                        uint32_t local = triangle_buffer[
                            triangle_index * 3 + review_import_turned(3, corner_index, mirrored)
                        ] - face.index_begin;
                        out_scene->indices[index_offset++] = (uint32_t)local_face_first_vertex +
                            (uint32_t)review_import_turned(face.num_indices, local, mirrored);
                    }
                }

                for (triangle_index = 0; triangle_index < triangle_count; triangle_index++) {
                    out_scene->tri_to_face[tri_offset] = (uint32_t)face_offset;
                    out_scene->tri_material[tri_offset] = material_slot;
                    /* `node_index` indexes `scene->nodes`, and ufbx guarantees
                       node->typed_id == that index, so it doubles as the
                       review_import_node index recorded for the Outliner. */
                    out_scene->tri_node[tri_offset] = (uint32_t)node_index;
                    tri_offset++;
                }
            }

            face_offset += 1;
        }

        free(triangle_buffer);
        logical_base += mesh->num_vertices;
    }

    /* Reconcile the fill against the count pass (belt-and-braces over the
       per-face check above): the published counts are the counted totals, so
       any drift here would mean silently wrong geometry. */
    if (vertex_offset != totals->corners || face_offset != totals->faces ||
        tri_offset != totals->triangles || index_offset != totals->triangles * 3 ||
        logical_base != totals->source_vertices) {
        review_import_set_error(out_error, "malformed FBX: mesh data drifted between the count and fill passes");
        return 0;
    }

    return 1;
}

/* Skin fill: walk the mesh-bearing nodes in the same order as the geometry fill
   and lay every logical vertex's influences down as one CSR row. Unskinned
   meshes (and vertices with no valid influence) still get a row — an empty one —
   so `skin_offsets` stays monotonic and indexable for every logical vertex in the
   scene, not just the skinned ones. Returns 1 on success, 0 with `out_error`
   set. */
static int review_import_fill_skin(
    const ufbx_scene *scene,
    review_import_scene *out_scene,
    const review_import_totals *totals,
    review_import_error *out_error
)
{
    size_t node_index;
    size_t logical_base = 0;
    size_t emitted = 0;
    size_t clusters_emitted = 0;
    size_t deformers_emitted = 0;
    uint32_t *cluster_map = NULL;
    size_t cluster_map_capacity = 0;

    /* Unskinned scene: `review_import_alloc_geometry` allocated nothing, and the
       Rust side marshals this to `skin: None`. */
    if (totals->skin_influences == 0) {
        return 1;
    }

    for (node_index = 0; node_index < scene->nodes.count; node_index++) {
        ufbx_node *node = scene->nodes.data[node_index];
        ufbx_mesh *mesh = node ? node->mesh : NULL;
        const ufbx_skin_deformer *deformer;
        size_t vertex_index;
        size_t cluster_index;

        if (!mesh || !mesh->vertex_position.exists) {
            continue;
        }

        deformer = review_import_mesh_skin(mesh);
        if (deformer) {
            /* This node's clusters, in deformer order, each with the bind matrix
               relative to *this node's* baked world space (an instanced mesh
               under two nodes gets two cluster sets, since their
               geometry_to_world differ). The local->global map is what the
               influence emit below records. */
            ufbx_matrix world_to_geometry;
            review_import_skin_deformer *info;
            int invertible;

            if (deformer->clusters.count > cluster_map_capacity) {
                size_t grown_bytes;
                uint32_t *grown = NULL;
                if (!review_import_mul_overflows(deformer->clusters.count, sizeof(uint32_t), &grown_bytes)) {
                    grown = (uint32_t*)realloc(cluster_map, grown_bytes);
                }
                if (!grown) {
                    free(cluster_map);
                    review_import_set_error(out_error, "out of memory while recording skin clusters");
                    return 0;
                }
                cluster_map = grown;
                cluster_map_capacity = deformer->clusters.count;
            }

            /* A zero-scaled mesh node has no inverse; its clusters then get the
               identity so the mesh at least stays where it was baked. */
            invertible = fabs(ufbx_matrix_determinant(&node->geometry_to_world)) > 1e-30;
            world_to_geometry = invertible
                ? ufbx_matrix_invert(&node->geometry_to_world)
                : ufbx_identity_matrix;

            for (cluster_index = 0; cluster_index < deformer->clusters.count; cluster_index++) {
                const ufbx_skin_cluster *cluster = deformer->clusters.data[cluster_index];
                review_import_skin_cluster *dst;
                ufbx_matrix bind;
                if (!cluster || !cluster->bone_node) {
                    cluster_map[cluster_index] = UINT32_MAX;
                    continue;
                }
                if (clusters_emitted >= totals->skin_clusters) {
                    free(cluster_map);
                    review_import_set_error(out_error, "malformed FBX: skin clusters drifted between the count and fill passes");
                    return 0;
                }
                dst = &out_scene->skin_clusters[clusters_emitted];
                dst->bone = cluster->bone_node->typed_id;
                dst->mesh_node = (uint32_t)node_index;
                bind = invertible
                    ? ufbx_matrix_mul(&cluster->geometry_to_bone, &world_to_geometry)
                    : ufbx_identity_matrix;
                review_import_write_matrix(dst->world_to_bone_bind, &bind);
                review_import_write_matrix_d(dst->mesh_node_to_bone, &cluster->mesh_node_to_bone);
                review_import_write_matrix_d(dst->bind_to_world, &cluster->bind_to_world);
                dst->name = review_import_dup_ufbx_string(cluster->name);
                if (!dst->name) {
                    free(cluster_map);
                    review_import_set_error(out_error, "out of memory while recording skin clusters");
                    return 0;
                }
                cluster_map[cluster_index] = (uint32_t)clusters_emitted;
                clusters_emitted++;
            }

            if (deformers_emitted >= totals->skin_deformers) {
                free(cluster_map);
                review_import_set_error(out_error, "malformed FBX: skin deformers drifted between the count and fill passes");
                return 0;
            }
            info = &out_scene->skin_deformers[deformers_emitted++];
            info->mesh_node = (uint32_t)node_index;
            info->method = review_import_skinning_method_code(deformer->skinning_method);
            info->max_weights_per_vertex = deformer->max_weights_per_vertex > UINT32_MAX
                ? UINT32_MAX
                : (uint32_t)deformer->max_weights_per_vertex;
        }

        for (vertex_index = 0; vertex_index < mesh->num_vertices; vertex_index++) {
            out_scene->skin_offsets[logical_base + vertex_index] = (uint32_t)emitted;
            emitted += review_import_skin_influences(
                deformer,
                vertex_index,
                out_scene->skin_bones + emitted,
                out_scene->skin_weights + emitted,
                out_scene->skin_influence_cluster + emitted,
                deformer ? cluster_map : NULL,
                totals->skin_influences - emitted
            );
        }
        logical_base += mesh->num_vertices;
    }
    free(cluster_map);

    /* The CSR terminator: row `source_vertices` is one past the last vertex. */
    out_scene->skin_offsets[totals->source_vertices] = (uint32_t)emitted;

    if (logical_base != totals->source_vertices || emitted != totals->skin_influences ||
        clusters_emitted != totals->skin_clusters || deformers_emitted != totals->skin_deformers) {
        review_import_set_error(out_error, "malformed FBX: skin weights drifted between the count and fill passes");
        return 0;
    }

    return 1;
}

/* The matrix a blend shape's normal *delta* rides into baked world space: the
   normal matrix with the node's scale divided back out.

   The base normal and the delta are not transformed alike, and cannot be. The
   base normal goes through `ufbx_matrix_for_normals` (`|det L| L^-T` for the
   node's linear map `L`) and is then *renormalized*; a delta is a difference of
   normals whose length is the shape's own, and it is added to that renormalized
   base before the sum is normalized (`review.glsl`'s morph stage, and
   `review_model::anim::deform_corner`). What makes the sum point where the
   file's `normalize(L^-T (n + d))` points is a delta taken through `L^-T` and
   divided by the same factor the base normal was: `L^-T d / |L^-T n|`. That
   factor depends on the base normal unless the scale is uniform, so this takes
   the per-node version of it - the cube root of `L^-T`'s determinant - which is
   exact for a uniform scale (`c I` divides to exactly the rotation) and the
   geometric mean of the axes for a non-uniform one.

   Taken through `ufbx_matrix_for_normals` unscaled instead, a uniform scale `s`
   scaled every delta by `s^2`: a centimeter file, whose 0.01 import parks in the
   node transforms, kept 1/10000 of its normal deltas, so a facial rig moved its
   vertices and never changed its shading. The exporter undoes exactly this
   (`export/deform.rs`). */
static ufbx_matrix review_import_normal_delta_matrix(const ufbx_matrix *geometry_to_world)
{
    ufbx_matrix matrix = ufbx_matrix_for_normals(geometry_to_world);
    double determinant = fabs(ufbx_matrix_determinant(geometry_to_world));
    size_t col;
    /* `matrix` is `|det| L^-T`; `|det|^(1/3) L^-T` is it times `|det|^(-2/3)`. */
    double scale = (determinant > 1e-300 && isfinite(determinant))
        ? 1.0 / cbrt(determinant * determinant)
        : 1.0;
    if (!isfinite(scale)) {
        scale = 1.0;
    }
    for (col = 0; col < 3; col++) {
        matrix.cols[col].x *= scale;
        matrix.cols[col].y *= scale;
        matrix.cols[col].z *= scale;
    }
    return matrix;
}

/* Blend shapes: one pass over the mesh-bearing nodes counting channels /
   keyframes / shapes / sparse offsets, an allocation, then the fill — the same
   count->fill discipline as the geometry. Shapes are published once per
   (node, shape) pair: an instanced mesh under two nodes has two logical-vertex
   blocks, so its offsets have to be emitted twice against different bases.
   Position offsets ride the node's linear map and normal deltas
   `review_import_normal_delta_matrix` here, so the GPU adds them to the baked
   vertex directly. `channel_of_element`
   (sized `scene->elements.count`, UINT32_MAX = none) records which output
   channel each ufbx blend channel became, for the animation pass; an instanced
   channel maps to its first occurrence. Returns 1 on success, 0 with
   `out_error` set. */
static int review_import_capture_morphs(
    const ufbx_scene *scene,
    review_import_scene *out_scene,
    uint32_t *channel_of_element,
    review_import_error *out_error
)
{
    size_t node_index;
    size_t channels = 0, keyframes = 0, shapes = 0, entries = 0;
    size_t channel_offset = 0, keyframe_offset = 0, shape_offset = 0, entry_offset = 0;
    int pass;

    for (pass = 0; pass < 2; pass++) {
        /* Start of the current node's block in the global logical numbering —
           the same running sum the geometry fill keeps. */
        size_t logical_base = 0;
        for (node_index = 0; node_index < scene->nodes.count; node_index++) {
            ufbx_node *node = scene->nodes.data[node_index];
            ufbx_mesh *mesh = node ? node->mesh : NULL;
            ufbx_matrix normal_matrix;
            size_t deformer_index;
            size_t node_base;

            if (!mesh || !mesh->vertex_position.exists) {
                continue;
            }
            node_base = logical_base;
            logical_base += mesh->num_vertices;
            normal_matrix = review_import_normal_delta_matrix(&node->geometry_to_world);

            for (deformer_index = 0; deformer_index < mesh->blend_deformers.count; deformer_index++) {
                const ufbx_blend_deformer *deformer = mesh->blend_deformers.data[deformer_index];
                size_t channel_index;
                if (!deformer) {
                    continue;
                }
                for (channel_index = 0; channel_index < deformer->channels.count; channel_index++) {
                    const ufbx_blend_channel *channel = deformer->channels.data[channel_index];
                    size_t key_index;
                    size_t first_keyframe = keyframe_offset;
                    if (!channel || channel->keyframes.count == 0) {
                        continue;
                    }
                    for (key_index = 0; key_index < channel->keyframes.count; key_index++) {
                        const ufbx_blend_keyframe *key = &channel->keyframes.data[key_index];
                        const ufbx_blend_shape *shape = key->shape;
                        size_t offset_index;
                        if (!shape) {
                            continue;
                        }
                        if (pass == 0) {
                            keyframes++;
                            shapes++;
                            for (offset_index = 0; offset_index < shape->num_offsets; offset_index++) {
                                if (offset_index < shape->offset_vertices.count &&
                                    shape->offset_vertices.data[offset_index] < mesh->num_vertices &&
                                    offset_index < shape->position_offsets.count) {
                                    entries++;
                                }
                            }
                            continue;
                        }
                        /* Fill. */
                        if (keyframe_offset >= keyframes || shape_offset >= shapes) {
                            review_import_set_error(out_error, "malformed FBX: blend shapes drifted between the count and fill passes");
                            return 0;
                        }
                        out_scene->morph_shapes[shape_offset].name = review_import_dup_ufbx_string(shape->name);
                        if (!out_scene->morph_shapes[shape_offset].name) {
                            review_import_set_error(out_error, "out of memory while recording blend shapes");
                            return 0;
                        }
                        out_scene->morph_keyframes[keyframe_offset].shape = (uint32_t)shape_offset;
                        out_scene->morph_keyframes[keyframe_offset].target_weight = (float)key->target_weight;
                        keyframe_offset++;
                        for (offset_index = 0; offset_index < shape->num_offsets; offset_index++) {
                            review_import_morph_entry *dst;
                            ufbx_vec3 position, normal;
                            double offset_weight = 1.0;
                            if (!(offset_index < shape->offset_vertices.count &&
                                  shape->offset_vertices.data[offset_index] < mesh->num_vertices &&
                                  offset_index < shape->position_offsets.count)) {
                                continue;
                            }
                            if (entry_offset >= entries) {
                                review_import_set_error(out_error, "malformed FBX: blend shapes drifted between the count and fill passes");
                                return 0;
                            }
                            /* Blender's per-offset weights scale the offset, as
                               ufbx's own `ufbx_add_blend_shape_vertex_offsets` does. */
                            if (offset_index < shape->offset_weights.count) {
                                offset_weight = shape->offset_weights.data[offset_index];
                            }
                            position = shape->position_offsets.data[offset_index];
                            position.x *= offset_weight;
                            position.y *= offset_weight;
                            position.z *= offset_weight;
                            position = ufbx_transform_direction(&node->geometry_to_world, position);
                            if (offset_index < shape->normal_offsets.count) {
                                normal = shape->normal_offsets.data[offset_index];
                                normal.x *= offset_weight;
                                normal.y *= offset_weight;
                                normal.z *= offset_weight;
                                normal = ufbx_transform_direction(&normal_matrix, normal);
                            } else {
                                normal = ufbx_zero_vec3;
                            }
                            dst = &out_scene->morph_entries[entry_offset++];
                            dst->logical_vertex = (uint32_t)(node_base + shape->offset_vertices.data[offset_index]);
                            dst->shape = (uint32_t)shape_offset;
                            dst->position[0] = (float)position.x;
                            dst->position[1] = (float)position.y;
                            dst->position[2] = (float)position.z;
                            dst->normal[0] = (float)normal.x;
                            dst->normal[1] = (float)normal.y;
                            dst->normal[2] = (float)normal.z;
                        }
                        shape_offset++;
                    }
                    if (pass == 0) {
                        channels++;
                        continue;
                    }
                    if (channel_offset >= channels) {
                        review_import_set_error(out_error, "malformed FBX: blend shapes drifted between the count and fill passes");
                        return 0;
                    }
                    out_scene->morph_channels[channel_offset].name = review_import_dup_ufbx_string(channel->name);
                    if (!out_scene->morph_channels[channel_offset].name) {
                        review_import_set_error(out_error, "out of memory while recording blend shapes");
                        return 0;
                    }
                    out_scene->morph_channels[channel_offset].mesh_node = (uint32_t)node_index;
                    out_scene->morph_channels[channel_offset].rest_weight = (float)channel->weight;
                    out_scene->morph_channels[channel_offset].keyframe_first = (uint32_t)first_keyframe;
                    out_scene->morph_channels[channel_offset].keyframe_count = (uint32_t)(keyframe_offset - first_keyframe);
                    if (channel->element_id < scene->elements.count &&
                        channel_of_element[channel->element_id] == UINT32_MAX) {
                        channel_of_element[channel->element_id] = (uint32_t)channel_offset;
                    }
                    channel_offset++;
                }
            }
        }

        if (pass == 0) {
            if (channels == 0) {
                return 1;
            }
            if (channels > UINT32_MAX || keyframes > UINT32_MAX || shapes > UINT32_MAX ||
                entries > UINT32_MAX) {
                review_import_set_error(out_error, "FBX blend shapes exceed the 32-bit limit");
                return 0;
            }
            out_scene->morph_channels = (review_import_morph_channel*)calloc(channels, sizeof(review_import_morph_channel));
            out_scene->morph_keyframes = (review_import_morph_keyframe*)calloc(keyframes > 0 ? keyframes : 1, sizeof(review_import_morph_keyframe));
            out_scene->morph_shapes = (review_import_morph_shape*)calloc(shapes > 0 ? shapes : 1, sizeof(review_import_morph_shape));
            out_scene->morph_entries = (review_import_morph_entry*)calloc(entries > 0 ? entries : 1, sizeof(review_import_morph_entry));
            if (!out_scene->morph_channels || !out_scene->morph_keyframes ||
                !out_scene->morph_shapes || !out_scene->morph_entries) {
                review_import_set_error(out_error, "out of memory while allocating blend shapes");
                return 0;
            }
            out_scene->morph_channel_count = channels;
            out_scene->morph_keyframe_count = keyframes;
            out_scene->morph_shape_count = shapes;
            out_scene->morph_entry_count = entries;
        }
    }

    if (channel_offset != channels || keyframe_offset != keyframes ||
        shape_offset != shapes || entry_offset != entries) {
        review_import_set_error(out_error, "malformed FBX: blend shapes drifted between the count and fill passes");
        return 0;
    }
    return 1;
}

/* The baked animation of every stack, kept between the count and fill passes
   so each stack is baked exactly once (the bake is the expensive part). A NULL
   entry is a stack whose bake failed — it is skipped, not fatal. */
typedef struct review_import_baked_stacks {
    ufbx_baked_anim **baked;
    size_t count;
} review_import_baked_stacks;

static void review_import_free_baked_stacks(review_import_baked_stacks *stacks)
{
    size_t index;
    if (!stacks->baked) {
        return;
    }
    for (index = 0; index < stacks->count; index++) {
        if (stacks->baked[index]) {
            ufbx_free_baked_anim(stacks->baked[index]);
        }
    }
    free(stacks->baked);
    stacks->baked = NULL;
    stacks->count = 0;
}

/* The "DeformPercent" property of a baked element, if the animation touched it
   — the blend channel's weight track (in percent). */
static const ufbx_baked_prop *review_import_deform_percent(const ufbx_baked_element *element)
{
    size_t index;
    for (index = 0; index < element->props.count; index++) {
        const ufbx_baked_prop *prop = &element->props.data[index];
        if (prop->name.length == 13 && memcmp(prop->name.data, "DeformPercent", 13) == 0) {
            return prop;
        }
    }
    return NULL;
}

/* Animation clips: bake every animation stack with ufbx (linear keys kept as
   authored, cubic segments resampled at the file's frame rate, no key
   reduction — the exact curve, not an approximation of it, though each key's
   value is narrowed to `float`), then count the tracks and keys, allocate,
   and fill. Node keys map straight onto our node table (ufbx's `typed_id` is
   the node's index); blend-channel keys are resolved through
   `channel_of_element`. Returns 1 on success, 0 with `out_error` set. */
static int review_import_capture_animation(
    const ufbx_scene *scene,
    review_import_scene *out_scene,
    const uint32_t *channel_of_element,
    int32_t *clip_of_stack,
    review_import_error *out_error
)
{
    review_import_baked_stacks stacks = { NULL, 0 };
    ufbx_bake_opts bake_opts;
    size_t stack_index;
    size_t node_tracks = 0, vec3_keys = 0, quat_keys = 0, morph_tracks = 0, scalar_keys = 0;
    size_t node_track_offset = 0, vec3_offset = 0, quat_offset = 0, morph_track_offset = 0, scalar_offset = 0;
    int ok = 0;

    if (scene->anim_stacks.count == 0) {
        return 1;
    }

    stacks.baked = (ufbx_baked_anim**)calloc(scene->anim_stacks.count, sizeof(ufbx_baked_anim*));
    if (!stacks.baked) {
        review_import_set_error(out_error, "out of memory while baking animation");
        return 0;
    }
    stacks.count = scene->anim_stacks.count;

    memset(&bake_opts, 0, sizeof(bake_opts));
    bake_opts.resample_rate = scene->settings.frames_per_second > 0.0
        ? scene->settings.frames_per_second
        : 30.0;
    bake_opts.key_reduction_enabled = false;
    bake_opts.trim_start_time = false;

    /* Count pass. */
    for (stack_index = 0; stack_index < scene->anim_stacks.count; stack_index++) {
        const ufbx_anim_stack *stack = scene->anim_stacks.data[stack_index];
        ufbx_error bake_error;
        ufbx_baked_anim *baked;
        size_t index;
        if (!stack || !stack->anim) {
            continue;
        }
        memset(&bake_error, 0, sizeof(bake_error));
        baked = ufbx_bake_anim(scene, stack->anim, &bake_opts, &bake_error);
        if (!baked) {
            /* One unbakeable stack must not cost the artist the model — the
               clip is simply absent. */
            continue;
        }
        stacks.baked[stack_index] = baked;
        for (index = 0; index < baked->nodes.count; index++) {
            const ufbx_baked_node *node = &baked->nodes.data[index];
            if (node->typed_id >= scene->nodes.count) {
                continue;
            }
            node_tracks++;
            vec3_keys += node->translation_keys.count + node->scale_keys.count;
            quat_keys += node->rotation_keys.count;
        }
        for (index = 0; index < baked->elements.count; index++) {
            const ufbx_baked_element *element = &baked->elements.data[index];
            const ufbx_baked_prop *prop;
            if (element->element_id >= scene->elements.count ||
                channel_of_element[element->element_id] == UINT32_MAX) {
                continue;
            }
            prop = review_import_deform_percent(element);
            if (!prop) {
                continue;
            }
            morph_tracks++;
            scalar_keys += prop->keys.count;
        }
    }

    if (node_tracks > UINT32_MAX || vec3_keys > UINT32_MAX || quat_keys > UINT32_MAX ||
        morph_tracks > UINT32_MAX || scalar_keys > UINT32_MAX) {
        review_import_set_error(out_error, "FBX animation exceeds the 32-bit key limit");
        goto cleanup;
    }

    out_scene->anim_stacks = (review_import_anim_stack*)calloc(scene->anim_stacks.count, sizeof(review_import_anim_stack));
    out_scene->anim_node_tracks = (review_import_node_track*)calloc(node_tracks > 0 ? node_tracks : 1, sizeof(review_import_node_track));
    out_scene->anim_vec3_keys = (review_import_vec3_key*)calloc(vec3_keys > 0 ? vec3_keys : 1, sizeof(review_import_vec3_key));
    out_scene->anim_quat_keys = (review_import_quat_key*)calloc(quat_keys > 0 ? quat_keys : 1, sizeof(review_import_quat_key));
    out_scene->anim_morph_tracks = (review_import_morph_track*)calloc(morph_tracks > 0 ? morph_tracks : 1, sizeof(review_import_morph_track));
    out_scene->anim_scalar_keys = (review_import_scalar_key*)calloc(scalar_keys > 0 ? scalar_keys : 1, sizeof(review_import_scalar_key));
    if (!out_scene->anim_stacks || !out_scene->anim_node_tracks || !out_scene->anim_vec3_keys ||
        !out_scene->anim_quat_keys || !out_scene->anim_morph_tracks || !out_scene->anim_scalar_keys) {
        review_import_set_error(out_error, "out of memory while allocating animation");
        goto cleanup;
    }
    /* Published counts grow as stacks are filled, so a failed fill frees
       exactly what was recorded. */
    out_scene->anim_node_track_count = node_tracks;
    out_scene->anim_vec3_key_count = vec3_keys;
    out_scene->anim_quat_key_count = quat_keys;
    out_scene->anim_morph_track_count = morph_tracks;
    out_scene->anim_scalar_key_count = scalar_keys;

    /* Fill pass. */
    for (stack_index = 0; stack_index < scene->anim_stacks.count; stack_index++) {
        const ufbx_anim_stack *stack = scene->anim_stacks.data[stack_index];
        const ufbx_baked_anim *baked = stacks.baked[stack_index];
        review_import_anim_stack *dst;
        size_t index;
        if (!baked || !stack) {
            continue;
        }
        dst = &out_scene->anim_stacks[out_scene->anim_stack_count];
        dst->name = review_import_dup_ufbx_string(stack->name);
        if (!dst->name) {
            review_import_set_error(out_error, "out of memory while recording animation clips");
            goto cleanup;
        }
        /* Which clip this stack became, for the extras' authored curves. */
        if (clip_of_stack) {
            clip_of_stack[stack_index] = (int32_t)out_scene->anim_stack_count;
        }
        out_scene->anim_stack_count++;
        dst->time_begin = stack->time_begin;
        dst->time_end = stack->time_end;
        /* A stack that declares no range still has keys somewhere; the baked
           key range is the honest fallback, so the clip is playable at all. */
        if (!(dst->time_end > dst->time_begin) && baked->key_time_max > baked->key_time_min) {
            dst->time_begin = baked->key_time_min;
            dst->time_end = baked->key_time_max;
        }
        dst->node_track_first = (uint32_t)node_track_offset;
        dst->morph_track_first = (uint32_t)morph_track_offset;

        for (index = 0; index < baked->nodes.count; index++) {
            const ufbx_baked_node *node = &baked->nodes.data[index];
            review_import_node_track *track;
            size_t key;
            if (node->typed_id >= scene->nodes.count) {
                continue;
            }
            if (node_track_offset >= node_tracks ||
                vec3_offset + node->translation_keys.count + node->scale_keys.count > vec3_keys ||
                quat_offset + node->rotation_keys.count > quat_keys) {
                review_import_set_error(out_error, "malformed FBX: animation drifted between the count and fill passes");
                goto cleanup;
            }
            track = &out_scene->anim_node_tracks[node_track_offset++];
            track->node = node->typed_id;
            track->translation_first = (uint32_t)vec3_offset;
            track->translation_count = (uint32_t)node->translation_keys.count;
            for (key = 0; key < node->translation_keys.count; key++) {
                const ufbx_baked_vec3 *src = &node->translation_keys.data[key];
                review_import_vec3_key *out = &out_scene->anim_vec3_keys[vec3_offset++];
                out->time = src->time;
                out->value[0] = (float)src->value.x;
                out->value[1] = (float)src->value.y;
                out->value[2] = (float)src->value.z;
            }
            track->rotation_first = (uint32_t)quat_offset;
            track->rotation_count = (uint32_t)node->rotation_keys.count;
            for (key = 0; key < node->rotation_keys.count; key++) {
                const ufbx_baked_quat *src = &node->rotation_keys.data[key];
                review_import_quat_key *out = &out_scene->anim_quat_keys[quat_offset++];
                out->time = src->time;
                out->value[0] = (float)src->value.x;
                out->value[1] = (float)src->value.y;
                out->value[2] = (float)src->value.z;
                out->value[3] = (float)src->value.w;
            }
            track->scale_first = (uint32_t)vec3_offset;
            track->scale_count = (uint32_t)node->scale_keys.count;
            for (key = 0; key < node->scale_keys.count; key++) {
                const ufbx_baked_vec3 *src = &node->scale_keys.data[key];
                review_import_vec3_key *out = &out_scene->anim_vec3_keys[vec3_offset++];
                out->time = src->time;
                out->value[0] = (float)src->value.x;
                out->value[1] = (float)src->value.y;
                out->value[2] = (float)src->value.z;
            }
        }
        dst->node_track_count = (uint32_t)(node_track_offset - dst->node_track_first);

        for (index = 0; index < baked->elements.count; index++) {
            const ufbx_baked_element *element = &baked->elements.data[index];
            const ufbx_baked_prop *prop;
            review_import_morph_track *track;
            size_t key;
            if (element->element_id >= scene->elements.count ||
                channel_of_element[element->element_id] == UINT32_MAX) {
                continue;
            }
            prop = review_import_deform_percent(element);
            if (!prop) {
                continue;
            }
            if (morph_track_offset >= morph_tracks || scalar_offset + prop->keys.count > scalar_keys) {
                review_import_set_error(out_error, "malformed FBX: animation drifted between the count and fill passes");
                goto cleanup;
            }
            track = &out_scene->anim_morph_tracks[morph_track_offset++];
            track->channel = channel_of_element[element->element_id];
            track->first = (uint32_t)scalar_offset;
            track->count = (uint32_t)prop->keys.count;
            for (key = 0; key < prop->keys.count; key++) {
                const ufbx_baked_vec3 *src = &prop->keys.data[key];
                review_import_scalar_key *out = &out_scene->anim_scalar_keys[scalar_offset++];
                out->time = src->time;
                /* ufbx's DeformPercent is a percentage; the channel weight is
                   its hundredth (`ufbx_evaluate_blend_weight` does the same). */
                out->value = (float)(src->value.x * 0.01);
            }
        }
        dst->morph_track_count = (uint32_t)(morph_track_offset - dst->morph_track_first);
    }

    if (node_track_offset != node_tracks || vec3_offset != vec3_keys || quat_offset != quat_keys ||
        morph_track_offset != morph_tracks || scalar_offset != scalar_keys) {
        review_import_set_error(out_error, "malformed FBX: animation drifted between the count and fill passes");
        goto cleanup;
    }
    ok = 1;

cleanup:
    review_import_free_baked_stacks(&stacks);
    return ok;
}

/* Capture the full scene-graph hierarchy (every node, mesh-bearing or not) for
   the Outliner. Walks `scene->nodes` in the same order as the geometry fill so
   `mesh_part_index` lines up with that traversal. Display metadata only —
   geometry is already world-baked by the fill pass. Returns 1 on success, 0
   with `out_error` set. */
static int review_import_capture_nodes(
    const ufbx_scene *scene,
    review_import_scene *out_scene,
    review_import_error *out_error
)
{
    size_t mesh_part_counter = 0;
    size_t node_index;

    if (scene->nodes.count == 0) {
        return 1;
    }

    /* `parent` / `mesh_part_index` are int32_t and `tri_node` entries uint32_t;
       reject a node table that can't be indexed by them. */
    if (scene->nodes.count > INT32_MAX) {
        review_import_set_error(out_error, "FBX scene graph exceeds the 32-bit node limit");
        return 0;
    }

    out_scene->nodes = (review_import_node*)calloc(scene->nodes.count, sizeof(review_import_node));
    if (!out_scene->nodes) {
        review_import_set_error(out_error, "out of memory while recording scene nodes");
        return 0;
    }
    out_scene->node_count = scene->nodes.count;

    for (node_index = 0; node_index < scene->nodes.count; node_index++) {
        ufbx_node *node = scene->nodes.data[node_index];
        review_import_node *dst = &out_scene->nodes[node_index];
        ufbx_matrix transform;
        size_t col;

        /* Both geometry passes tolerate a null entry in `scene->nodes`; this
           walk must agree with them, or a scene they load leaves the Outliner
           dereferencing nothing. The row stays as calloc left it — no name, no
           parent, no mesh part, kind `OTHER` — apart from an identity transform,
           world and local both, since an all-zero matrix is not one anything can
           be placed by and an all-zero rotation is not a rotation at all (the
           Rust side normalizes it, and a zero quaternion normalizes to NaN). */
        if (!node) {
            dst->parent = -1;
            dst->mesh_part_index = -1;
            for (col = 0; col < 4; col++) {
                dst->transform[col * 4 + col] = 1.0f;
            }
            dst->local_rotation[3] = 1.0f;
            dst->local_scale[0] = 1.0f;
            dst->local_scale[1] = 1.0f;
            dst->local_scale[2] = 1.0f;
            continue;
        }

        transform = node->node_to_world;
        dst->name = review_import_dup_ufbx_string(node->name);
        if (!dst->name) {
            review_import_set_error(out_error, "out of memory while recording scene node names");
            return 0;
        }

        dst->parent = node->parent ? (int32_t)node->parent->typed_id : -1;

        if (node->mesh && node->mesh->vertex_position.exists) {
            dst->mesh_part_index = (int32_t)mesh_part_counter++;
            /* The same `num_vertices` the count pass summed into
               `source_vertex_count`, kept per node so a scoped Verts stat is a
               sum of measured values rather than an apportioning. The count
               pass already rejected a scene whose running total exceeds
               UINT32_MAX, so no single mesh can overflow this. */
            dst->source_vertex_count = (uint32_t)node->mesh->num_vertices;
        } else {
            dst->mesh_part_index = -1;
        }

        /* Classify from the node's attribute. A node with no attribute at all is
           a transform-only null, which every DCC calls an empty / group. */
        if (!node->attrib) {
            dst->kind = REVIEW_IMPORT_NODE_EMPTY;
        } else {
            switch (node->attrib_type) {
            case UFBX_ELEMENT_MESH:   dst->kind = REVIEW_IMPORT_NODE_MESH; break;
            case UFBX_ELEMENT_BONE:   dst->kind = REVIEW_IMPORT_NODE_BONE; break;
            case UFBX_ELEMENT_LIGHT:  dst->kind = REVIEW_IMPORT_NODE_LIGHT; break;
            case UFBX_ELEMENT_CAMERA: dst->kind = REVIEW_IMPORT_NODE_CAMERA; break;
            case UFBX_ELEMENT_EMPTY:  dst->kind = REVIEW_IMPORT_NODE_EMPTY; break;
            default:                  dst->kind = REVIEW_IMPORT_NODE_OTHER; break;
            }
        }
        /* `node->bone` is set whenever the node carries a Skeleton attribute,
           including the exotic multi-attribute case `attrib_type` would miss. */
        if (node->bone) {
            dst->kind = REVIEW_IMPORT_NODE_BONE;
            dst->bone_radius = (float)node->bone->radius;
            dst->bone_relative_length = (float)node->bone->relative_length;
        }

        /* node_to_world is a column-major affine (4 columns of 3); expand to a
           full column-major 4x4 with the implicit [0,0,0,1] bottom row. */
        review_import_write_matrix(dst->transform, &transform);
        (void)col;

        /* The rest local transform — what animation keys replace. With the
           helper-node inherit handling every node is a plain parent × local
           product, so these compose back to `transform` — to `float`
           precision, not bit for bit: both are narrowed from ufbx's doubles
           here. */
        dst->local_translation[0] = (float)node->local_transform.translation.x;
        dst->local_translation[1] = (float)node->local_transform.translation.y;
        dst->local_translation[2] = (float)node->local_transform.translation.z;
        dst->local_rotation[0] = (float)node->local_transform.rotation.x;
        dst->local_rotation[1] = (float)node->local_transform.rotation.y;
        dst->local_rotation[2] = (float)node->local_transform.rotation.z;
        dst->local_rotation[3] = (float)node->local_transform.rotation.w;
        dst->local_scale[0] = (float)node->local_transform.scale.x;
        dst->local_scale[1] = (float)node->local_transform.scale.y;
        dst->local_scale[2] = (float)node->local_transform.scale.z;
    }

    return 1;
}

/* What `review_import_load_fbx` hands ufbx's progress callback: the caller's
   own function pointer plus its opaque user data. Lives on the load's stack, so
   it outlives every callback ufbx makes. */
typedef struct review_import_progress_ctx {
    review_import_progress_fn fn;
    void *user;
    /* Set when we answered "stop". ufbx has two cancel paths and only one of
       them says so: the plain read path fails with UFBX_ERROR_CANCELLED, but a
       cancel inside the bit stream (`ufbxi_bit_refill`) merely feeds the
       inflater zeroes, so it surfaces as "Bad DEFLATE data" — an ordinary parse
       error, indistinguishable from a genuinely corrupt file. Most binary FBX is
       deflate-compressed, so that is the *common* path. Recording our own answer
       is the only reliable signal. */
    int cancelled;
} review_import_progress_ctx;

static ufbx_progress_result review_import_progress_cb(void *user, const ufbx_progress *progress)
{
    review_import_progress_ctx *ctx = (review_import_progress_ctx*)user;
    if (ctx && ctx->fn && progress) {
        /* The sink answers whether the load is still wanted. Dropping a
           superseded result on arrival was never enough on its own: the parse
           of a 100 MB file runs to completion either way, and the viewer's
           whole point is that you can drop one model on it after another. */
        if (!ctx->fn(ctx->user, progress->bytes_read, progress->bytes_total)) {
            ctx->cancelled = 1;
            return UFBX_PROGRESS_CANCEL;
        }
    }
    return UFBX_PROGRESS_CONTINUE;
}

/* The one load both entry points share: `path` names the file to read, or, when
   `data` is non-NULL, the `size` bytes there are the file and `path` (which may
   be NULL) is only the name ufbx resolves relative texture paths against.
   Everything after the parse — the count/fill extraction and the capture — is
   the same walk either way (invariant 7). */
static int review_import_load(
    const char *path,
    const void *data,
    size_t size,
    review_import_scene *out_scene,
    review_import_extras *out_extras,
    review_import_error *out_error,
    review_import_progress_fn progress,
    void *progress_user
)
{
    ufbx_load_opts load_opts = { 0 };
    review_import_progress_ctx progress_ctx = { 0 };
    ufbx_error error;
    ufbx_scene *scene = NULL;
    review_import_totals totals = { 0 };
    int success = 0;
    int extras_dropped = 0;

    memset(&error, 0, sizeof(error));
    if (out_scene) {
        memset(out_scene, 0, sizeof(*out_scene));
    }
    if (out_extras) {
        memset(out_extras, 0, sizeof(*out_extras));
    }
    review_import_set_error(out_error, NULL);

    if ((!path && !data) || !out_scene) {
        review_import_set_error(out_error, "invalid import arguments");
        return 0;
    }

    load_opts.generate_missing_normals = true;
    /* Drop negative / zero / NaN skin weights at parse time so the bridge never
       has to publish an influence the model layer's validate would reject. */
    load_opts.clean_skin_weights = true;
    /* Normalize every file to meters so 1 world unit == 1 m regardless of the
       DCC's authoring units (Maya exports centimeters, so a 1 m cube is 100
       units otherwise). With the default space conversion (TRANSFORM_ROOT) the
       unit scale folds into the root transform and so into `geometry_to_world`,
       which we already apply to every vertex in the fill pass. */
    load_opts.target_unit_meters = 1.0;
    /* Make every node a plain `parent_world × local` product by letting ufbx
       insert scale-helper nodes for the non-standard inherit modes (3ds Max's
       segment-scale compensation). The rest local transforms captured below
       then compose back to `node_to_world` with no correction term — exact up
       to the `float` both are narrowed to — which is what lets a pose be
       recomposed from them at runtime. */
    load_opts.inherit_mode_handling = UFBX_INHERIT_MODE_HANDLING_HELPER_NODES;
    if (progress) {
        progress_ctx.fn = progress;
        progress_ctx.user = progress_user;
        progress_ctx.cancelled = 0;
        load_opts.progress_cb.fn = &review_import_progress_cb;
        load_opts.progress_cb.user = &progress_ctx;
        /* Roughly 0.5% of a 100 MB file per report: often enough that the bar
           moves smoothly, rare enough that the callback never shows up in a
           profile of the parse. */
        load_opts.progress_interval_hint = 512 * 1024;
    }
    if (data) {
        /* ufbx resolves each texture's `filename` against this, exactly as it
           does against the path `ufbx_load_file` is given. */
        if (path) {
            load_opts.filename.data = path;
            load_opts.filename.length = strlen(path);
        }
        scene = ufbx_load_memory(data, size, &load_opts, &error);
    } else {
        scene = ufbx_load_file(path, &load_opts, &error);
    }
    if (!scene) {
        char buffer[256];
        /* A cancelled parse is not a failure to report: the caller asked for it,
           and its own generation check is what will discard this call. Our own
           flag decides, not `error.type` — see the note on the context struct:
           a cancel inside the bit stream is reported as a DEFLATE error, which
           is the path most binary FBX takes. */
        if ((progress && progress_ctx.cancelled) || error.type == UFBX_ERROR_CANCELLED) {
            return REVIEW_IMPORT_CANCELLED;
        }
        ufbx_format_error(buffer, sizeof(buffer), &error);
        review_import_set_error(out_error, buffer);
        return REVIEW_IMPORT_FAILED;
    }

    /* Record what the file claimed its unit was, before our target_unit_meters
       normalization rescaled everything to meters. Surfaced in the stats panel
       so a mis-authored export is visible rather than silently trusted. */
    out_scene->source_unit_meters = (float)scene->settings.original_unit_meters;
    out_scene->frames_per_second = scene->settings.frames_per_second;
    out_scene->axis_right = (uint32_t)scene->settings.axes.right;
    out_scene->axis_up = (uint32_t)scene->settings.axes.up;
    out_scene->axis_front = (uint32_t)scene->settings.axes.front;

    if (!review_import_count_pass(scene, out_scene, &totals, out_error)) {
        goto cleanup;
    }

    /* No mesh is not on its own a reason to refuse the file: an animation saved
       apart from its character is a skeleton and its clips, and the viewer shows
       it as exactly that. Only a file with nothing to draw either way is one. */
    if ((totals.corners == 0 || totals.triangles == 0) && scene->bones.count == 0) {
        review_import_set_error(out_error, "no mesh or skeleton found in FBX");
        goto cleanup;
    }

    if (!review_import_alloc_geometry(out_scene, &totals, out_error) ||
        !review_import_fill_pass(scene, out_scene, &totals, out_error) ||
        !review_import_fill_skin(scene, out_scene, &totals, out_error) ||
        !review_import_capture_nodes(scene, out_scene, out_error)) {
        goto cleanup;
    }

    /* Blend shapes, then the animation that drives them (and the nodes). The
       element -> channel map is what links a baked "DeformPercent" track back
       to the channel the morph pass published — and, with the stack -> clip
       map, what the source-property capture resolves its animated targets
       through. */
    {
        uint32_t *channel_of_element = NULL;
        int32_t *clip_of_stack = NULL;
        int captured;
        if (scene->elements.count > 0) {
            channel_of_element = (uint32_t*)calloc(scene->elements.count, sizeof(uint32_t));
            if (!channel_of_element) {
                review_import_set_error(out_error, "out of memory while recording blend shapes");
                goto cleanup;
            }
            memset(channel_of_element, 0xFF, scene->elements.count * sizeof(uint32_t));
        }
        if (scene->anim_stacks.count > 0) {
            clip_of_stack = (int32_t*)calloc(scene->anim_stacks.count, sizeof(int32_t));
            if (!clip_of_stack) {
                free(channel_of_element);
                review_import_set_error(out_error, "out of memory while recording animation clips");
                goto cleanup;
            }
            memset(clip_of_stack, 0xFF, scene->anim_stacks.count * sizeof(int32_t));
        }
        captured = review_import_capture_morphs(scene, out_scene, channel_of_element, out_error) &&
            review_import_capture_animation(scene, out_scene, channel_of_element, clip_of_stack, out_error);
        if (captured && out_extras) {
            /* The deduplicated material table's sources, for the capture's
               material properties and animated-material targets. */
            const ufbx_material **material_sources = NULL;
            int extras_captured = 1;
            if (out_scene->material_count > 0) {
                size_t index;
                material_sources = (const ufbx_material**)calloc(out_scene->material_count, sizeof(const ufbx_material*));
                if (!material_sources) {
                    extras_captured = 0;
                    review_import_set_error(out_error, "out of memory while recording source properties");
                }
                for (index = 0; material_sources && index < out_scene->material_count; index++) {
                    material_sources[index] = (const ufbx_material*)out_scene->materials[index].source;
                }
            }
            if (extras_captured) {
                extras_captured = review_import_capture_extras(scene, material_sources, out_scene->material_count,
                                                               channel_of_element, clip_of_stack, out_extras, out_error);
            }
            free((void*)material_sources);
            /* A failed capture costs the export its source properties, not the
               viewer its model: drop it (zeroed, so nothing is freed twice) and
               say so through the return code, with `out_error` saying why. */
            if (!extras_captured) {
                review_import_free_extras(out_extras);
                extras_dropped = 1;
            }
        }
        free(channel_of_element);
        free(clip_of_stack);
        if (!captured) {
            goto cleanup;
        }
    }

    success = extras_dropped ? REVIEW_IMPORT_LOADED_WITHOUT_EXTRAS : 1;

cleanup:
    if (!success) {
        review_import_free_scene(out_scene);
        if (out_extras) {
            review_import_free_extras(out_extras);
        }
    }
    if (scene) {
        ufbx_free_scene(scene);
    }
    return success;
}

int review_import_load_fbx(
    const char *path,
    review_import_scene *out_scene,
    review_import_extras *out_extras,
    review_import_error *out_error,
    review_import_progress_fn progress,
    void *progress_user
)
{
    return review_import_load(path, NULL, 0, out_scene, out_extras, out_error, progress, progress_user);
}

int review_import_load_fbx_memory(
    const void *data,
    size_t size,
    const char *filename,
    review_import_scene *out_scene,
    review_import_extras *out_extras,
    review_import_error *out_error,
    review_import_progress_fn progress,
    void *progress_user
)
{
    if (!data) {
        review_import_set_error(out_error, "invalid import arguments");
        return 0;
    }
    return review_import_load(filename, data, size, out_scene, out_extras, out_error, progress, progress_user);
}
