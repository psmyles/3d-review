#pragma clang diagnostic ignored "-Wmissing-prototypes"

#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct PaletteEntry
{
    float4 r0;
    float4 r1;
    float4 r2;
};

struct DeformLane
{
    uint influence_first;
    uint influence_count;
    uint morph_first;
    uint morph_count;
};

struct deform_lanes
{
    DeformLane lanes[1];
};

struct MorphEntry
{
    uint shape;
    float px;
    float py;
    float pz;
    float nx;
    float ny;
    float nz;
};

struct morph_deltas
{
    MorphEntry morphs[1];
};

struct MorphWeight
{
    float value;
};

struct morph_weights
{
    MorphWeight weights[1];
};

struct InfluenceEntry
{
    uint entry;
    float weight;
};

struct deform_influences
{
    InfluenceEntry influences[1];
};

struct PaletteEntry_1
{
    float4 r0;
    float4 r1;
    float4 r2;
};

struct deform_palette
{
    PaletteEntry_1 palette[1];
};

struct LineVertex
{
    float px;
    float py;
    float pz;
    uint normal;
    float u;
    float v;
    uint tangent;
    uint color;
};

struct line_vertices
{
    LineVertex line_vertex[1];
};

struct scene_vs
{
    float4x4 view_projection;
    float4x4 inv_view_projection;
    float4 render_options;
    float4 camera_position;
    float4 env_params;
    float4 projection_params;
    float4x4 view;
    float4 selection_color;
};

struct LineIndex
{
    uint index;
};

struct line_indices
{
    LineIndex line_index[1];
};

struct main0_out
{
    float3 v_corner_a [[user(locn0)]];
    float3 v_corner_b [[user(locn1)]];
    float3 v_corner_c [[user(locn2)]];
    float4 gl_Position [[position]];
};

static inline __attribute__((always_inline))
uint4 deform_lane(thread const uint& vertex0, const device deform_lanes& _47)
{
    return uint4(_47.lanes[vertex0].influence_first, _47.lanes[vertex0].influence_count, _47.lanes[vertex0].morph_first, _47.lanes[vertex0].morph_count);
}

static inline __attribute__((always_inline))
float3 palette_point(thread const PaletteEntry& m, thread const float3& p)
{
    float4 _83 = float4(p, 1.0);
    return float3(dot(m.r0, _83), dot(m.r1, _83), dot(m.r2, _83));
}

static inline __attribute__((always_inline))
float3 palette_direction(thread const PaletteEntry& m, thread const float3& v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

static inline __attribute__((always_inline))
void apply_deform(thread const uint4& lane, thread float3& position, thread float3& normal, thread float3& tangent, const device morph_deltas& _144, const device morph_weights& _176, const device deform_influences& _239, const device deform_palette& _256)
{
    bool _124 = dot(normal, normal) > 9.9999999600419720025001879548654e-13;
    for (uint m = 0u; m < lane.w; m++)
    {
        uint _149 = lane.z + m;
        position += (float3(_144.morphs[_149].px, _144.morphs[_149].py, _144.morphs[_149].pz) * _176.weights[_144.morphs[_149].shape].value);
        if (_124)
        {
            normal += (float3(_144.morphs[_149].nx, _144.morphs[_149].ny, _144.morphs[_149].nz) * _176.weights[_144.morphs[_149].shape].value);
        }
    }
    if (lane.y == 0u)
    {
        return;
    }
    float3 blended_position = float3(0.0);
    float3 blended_normal = float3(0.0);
    float3 blended_tangent = float3(0.0);
    float total = 0.0;
    for (uint i = 0u; i < lane.y; i++)
    {
        uint _243 = lane.x + i;
        PaletteEntry _522 = PaletteEntry{ _256.palette[_239.influences[_243].entry].r0, _256.palette[_239.influences[_243].entry].r1, _256.palette[_239.influences[_243].entry].r2 };
        PaletteEntry param = _522;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _239.influences[_243].weight);
        PaletteEntry param_2 = _522;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _239.influences[_243].weight);
        PaletteEntry param_4 = _522;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _239.influences[_243].weight);
        total += _239.influences[_243].weight;
    }
    if (total <= 0.0)
    {
        return;
    }
    if (abs(total - 1.0) > 9.9999999747524270787835121154785e-07)
    {
        float _318 = 1.0 / total;
        blended_position *= _318;
        blended_normal *= _318;
        blended_tangent *= _318;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

static inline __attribute__((always_inline))
float3 line_corner_position(thread const uint& vertex0, const device deform_lanes& _47, const device morph_deltas& _144, const device morph_weights& _176, const device deform_influences& _239, const device deform_palette& _256, const device line_vertices& _338, constant scene_vs& su)
{
    float3 position = float3(_338.line_vertex[vertex0].px, _338.line_vertex[vertex0].py, _338.line_vertex[vertex0].pz);
    bool _375 = su.camera_position.w > 0.5;
    bool _383;
    if (_375)
    {
        _383 = (_338.line_vertex[vertex0].tangent & 536870912u) != 0u;
    }
    else
    {
        _383 = _375;
    }
    if (_383)
    {
        float3 normal = float3(0.0);
        float3 tangent = float3(0.0);
        uint param = vertex0;
        uint4 param_1 = deform_lane(param, _47);
        float3 param_2 = position;
        float3 param_3 = normal;
        float3 param_4 = tangent;
        apply_deform(param_1, param_2, param_3, param_4, _144, _176, _239, _256);
        position = param_2;
        normal = param_3;
        tangent = param_4;
    }
    return position;
}

vertex main0_out main0(constant scene_vs& su [[buffer(0)]], const device deform_influences& _239 [[buffer(8)]], const device deform_palette& _256 [[buffer(9)]], const device morph_deltas& _144 [[buffer(10)]], const device morph_weights& _176 [[buffer(11)]], const device line_vertices& _338 [[buffer(12)]], const device line_indices& _421 [[buffer(13)]], const device deform_lanes& _47 [[buffer(14)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    uint _409 = uint(int(gl_VertexIndex));
    uint _412 = _409 / 3u;
    uint _423 = 3u * _412;
    uint param = _421.line_index[_423].index;
    float4 _433 = su.view_projection * float4(line_corner_position(param, _47, _144, _176, _239, _256, _338, su), 1.0);
    uint param_1 = _421.line_index[_423 + 1u].index;
    float4 _448 = su.view_projection * float4(line_corner_position(param_1, _47, _144, _176, _239, _256, _338, su), 1.0);
    uint param_2 = _421.line_index[_423 + 2u].index;
    float4 _463 = su.view_projection * float4(line_corner_position(param_2, _47, _144, _176, _239, _256, _338, su), 1.0);
    uint _468 = _409 - (_412 * 3u);
    float4 _475;
    if (_468 == 0u)
    {
        _475 = _433;
    }
    else
    {
        _475 = select(_463, _448, bool4(_468 == 1u));
    }
    out.gl_Position = _475;
    out.v_corner_a = _433.xyw;
    out.v_corner_b = _448.xyw;
    out.v_corner_c = _463.xyw;
    return out;
}

