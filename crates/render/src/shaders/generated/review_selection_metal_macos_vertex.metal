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

struct main0_out
{
    float3 v_normal [[user(locn0)]];
    float2 v_uv [[user(locn1)]];
    float4 v_color [[user(locn2)]];
    float3 v_world_position [[user(locn3)]];
    float4 v_tangent [[user(locn4)]];
    float4 gl_Position [[position]];
};

struct main0_in
{
    float3 in_position [[attribute(0)]];
    uint in_normal [[attribute(1)]];
    float2 in_uv [[attribute(2)]];
    uint in_tangent [[attribute(3)]];
    float4 in_color [[attribute(4)]];
};

static inline __attribute__((always_inline))
float3 octahedral_direction(thread const float2& folded)
{
    float _64 = (1.0 - abs(folded.x)) - abs(folded.y);
    float3 v = float3(folded, _64);
    if (_64 < 0.0)
    {
        float2 _93 = (float2(1.0) - abs(folded.yx)) * float2((folded.x >= 0.0) ? 1.0 : (-1.0), (folded.y >= 0.0) ? 1.0 : (-1.0));
        float3 _599 = v;
        _599.x = _93.x;
        _599.y = _93.y;
        v = _599;
    }
    return fast::normalize(v);
}

static inline __attribute__((always_inline))
float3 unpack_normal(thread const uint& normal, thread const uint& tangent)
{
    if ((tangent & 268435456u) != 0u)
    {
        return float3(0.0);
    }
    float2 param = float2(int2(int(normal << uint(16)), int(normal)) >> int2(16)) * float2(3.0518509447574615478515625e-05);
    return octahedral_direction(param);
}

static inline __attribute__((always_inline))
float4 unpack_tangent(thread const uint& tangent)
{
    float _137 = ((tangent & 1073741824u) != 0u) ? (-1.0) : 1.0;
    if ((tangent & 2147483648u) != 0u)
    {
        return float4(0.0, 0.0, 0.0, _137);
    }
    float2 param = float2(int2(int(tangent << uint(18)), int(tangent << uint(4))) >> int2(18)) * float2(0.00012208521366119384765625);
    return float4(octahedral_direction(param), _137);
}

static inline __attribute__((always_inline))
uint4 deform_lane(thread const uint& vertex0, const device deform_lanes& _180)
{
    return uint4(_180.lanes[vertex0].influence_first, _180.lanes[vertex0].influence_count, _180.lanes[vertex0].morph_first, _180.lanes[vertex0].morph_count);
}

static inline __attribute__((always_inline))
float3 palette_point(thread const PaletteEntry& m, thread const float3& p)
{
    float4 _214 = float4(p, 1.0);
    return float3(dot(m.r0, _214), dot(m.r1, _214), dot(m.r2, _214));
}

static inline __attribute__((always_inline))
float3 palette_direction(thread const PaletteEntry& m, thread const float3& v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

static inline __attribute__((always_inline))
void apply_deform(thread const uint4& lane, thread float3& position, thread float3& normal, thread float3& tangent, const device morph_deltas& _273, const device morph_weights& _302, const device deform_influences& _362, const device deform_palette& _379)
{
    bool _254 = dot(normal, normal) > 9.9999999600419720025001879548654e-13;
    for (uint m = 0u; m < lane.w; m++)
    {
        uint _277 = lane.z + m;
        position += (float3(_273.morphs[_277].px, _273.morphs[_277].py, _273.morphs[_277].pz) * _302.weights[_273.morphs[_277].shape].value);
        if (_254)
        {
            normal += (float3(_273.morphs[_277].nx, _273.morphs[_277].ny, _273.morphs[_277].nz) * _302.weights[_273.morphs[_277].shape].value);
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
        uint _366 = lane.x + i;
        PaletteEntry _588 = PaletteEntry{ _379.palette[_362.influences[_366].entry].r0, _379.palette[_362.influences[_366].entry].r1, _379.palette[_362.influences[_366].entry].r2 };
        PaletteEntry param = _588;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _362.influences[_366].weight);
        PaletteEntry param_2 = _588;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _362.influences[_366].weight);
        PaletteEntry param_4 = _588;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _362.influences[_366].weight);
        total += _362.influences[_366].weight;
    }
    if (total <= 0.0)
    {
        return;
    }
    if (abs(total - 1.0) > 9.9999999747524270787835121154785e-07)
    {
        float _441 = 1.0 / total;
        blended_position *= _441;
        blended_normal *= _441;
        blended_tangent *= _441;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

vertex main0_out main0(main0_in in [[stage_in]], constant scene_vs& su [[buffer(0)]], const device deform_influences& _362 [[buffer(8)]], const device deform_palette& _379 [[buffer(9)]], const device morph_deltas& _273 [[buffer(10)]], const device morph_weights& _302 [[buffer(11)]], const device deform_lanes& _180 [[buffer(12)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    float3 position = in.in_position;
    uint param = in.in_normal;
    uint param_1 = in.in_tangent;
    float3 normal = unpack_normal(param, param_1);
    uint param_2 = in.in_tangent;
    float4 _470 = unpack_tangent(param_2);
    float3 tangent = _470.xyz;
    bool _481 = su.camera_position.w > 0.5;
    bool _488;
    if (_481)
    {
        _488 = (in.in_tangent & 536870912u) != 0u;
    }
    else
    {
        _488 = _481;
    }
    if (_488)
    {
        uint param_3 = uint(int(gl_VertexIndex));
        uint4 param_4 = deform_lane(param_3, _180);
        float3 param_5 = position;
        float3 param_6 = normal;
        float3 param_7 = tangent;
        apply_deform(param_4, param_5, param_6, param_7, _273, _302, _362, _379);
        position = param_5;
        normal = param_6;
        tangent = param_7;
        float _511 = dot(param_6, param_6);
        if (_511 > 9.9999999600419720025001879548654e-13)
        {
            normal *= rsqrt(_511);
        }
        float _523 = dot(tangent, tangent);
        if (_523 > 9.9999999600419720025001879548654e-13)
        {
            tangent *= rsqrt(_523);
        }
    }
    out.gl_Position = su.view_projection * float4(position, 1.0);
    out.v_normal = normal;
    out.v_uv = in.in_uv;
    out.v_color = in.in_color;
    out.v_world_position = position;
    out.v_tangent = float4(tangent, _470.w);
    return out;
}

