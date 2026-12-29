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

struct MorphWeight
{
    float value;
};

struct InfluenceEntry
{
    uint entry;
    float weight;
};

ByteAddressBuffer _180 : register(t4);
ByteAddressBuffer _273 : register(t2);
ByteAddressBuffer _302 : register(t3);
ByteAddressBuffer _362 : register(t0);
ByteAddressBuffer _379 : register(t1);
cbuffer scene_vs : register(b0)
{
    row_major float4x4 su_view_projection : packoffset(c0);
    row_major float4x4 su_inv_view_projection : packoffset(c4);
    float4 su_render_options : packoffset(c8);
    float4 su_camera_position : packoffset(c9);
    float4 su_env_params : packoffset(c10);
    float4 su_projection_params : packoffset(c11);
    row_major float4x4 su_view : packoffset(c12);
    float4 su_selection_color : packoffset(c16);
};


static float4 gl_Position;
static int gl_VertexIndex;
static float3 in_position;
static uint in_normal;
static uint in_tangent;
static float3 v_normal;
static float2 v_uv;
static float2 in_uv;
static float4 v_color;
static float4 in_color;
static float3 v_world_position;
static float4 v_tangent;

struct SPIRV_Cross_Input
{
    float3 in_position : TEXCOORD0;
    uint in_normal : TEXCOORD1;
    float2 in_uv : TEXCOORD2;
    uint in_tangent : TEXCOORD3;
    float4 in_color : TEXCOORD4;
    uint gl_VertexIndex : SV_VertexID;
};

struct SPIRV_Cross_Output
{
    float3 v_normal : TEXCOORD0;
    float2 v_uv : TEXCOORD1;
    float4 v_color : TEXCOORD2;
    float3 v_world_position : TEXCOORD3;
    float4 v_tangent : TEXCOORD4;
    float4 gl_Position : SV_Position;
};

float3 octahedral_direction(float2 folded)
{
    float _64 = (1.0f - abs(folded.x)) - abs(folded.y);
    float3 v = float3(folded, _64);
    if (_64 < 0.0f)
    {
        float2 _93 = (1.0f.xx - abs(folded.yx)) * float2((folded.x >= 0.0f) ? 1.0f : (-1.0f), (folded.y >= 0.0f) ? 1.0f : (-1.0f));
        float3 _599 = v;
        _599.x = _93.x;
        _599.y = _93.y;
        v = _599;
    }
    return normalize(v);
}

float3 unpack_normal(uint normal, uint tangent)
{
    if ((tangent & 268435456u) != 0u)
    {
        return 0.0f.xxx;
    }
    float2 param = float2(int2(int(normal << uint(16)), int(normal)) >> int2(16, 16)) * 3.0518509447574615478515625e-05f.xx;
    return octahedral_direction(param);
}

float4 unpack_tangent(uint tangent)
{
    float _137 = ((tangent & 1073741824u) != 0u) ? (-1.0f) : 1.0f;
    if ((tangent & 2147483648u) != 0u)
    {
        return float4(0.0f, 0.0f, 0.0f, _137);
    }
    float2 param = float2(int2(int(tangent << uint(18)), int(tangent << uint(4))) >> int2(18, 18)) * 0.00012208521366119384765625f.xx;
    return float4(octahedral_direction(param), _137);
}

uint4 deform_lane(uint vertex)
{
    DeformLane _185;
    _185.influence_first = _180.Load(vertex * 16 + 0);
    _185.influence_count = _180.Load(vertex * 16 + 4);
    _185.morph_first = _180.Load(vertex * 16 + 8);
    _185.morph_count = _180.Load(vertex * 16 + 12);
    return uint4(_185.influence_first, _185.influence_count, _185.morph_first, _185.morph_count);
}

float3 palette_point(PaletteEntry m, float3 p)
{
    float4 _214 = float4(p, 1.0f);
    return float3(dot(m.r0, _214), dot(m.r1, _214), dot(m.r2, _214));
}

float3 palette_direction(PaletteEntry m, float3 v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

void apply_deform(uint4 lane, inout float3 position, inout float3 normal, inout float3 tangent)
{
    bool _254 = dot(normal, normal) > 9.9999999600419720025001879548654e-13f;
    for (uint m = 0u; m < lane.w; m++)
    {
        MorphEntry _280;
        _280.shape = _273.Load((lane.z + m) * 28 + 0);
        _280.px = asfloat(_273.Load((lane.z + m) * 28 + 4));
        _280.py = asfloat(_273.Load((lane.z + m) * 28 + 8));
        _280.pz = asfloat(_273.Load((lane.z + m) * 28 + 12));
        _280.nx = asfloat(_273.Load((lane.z + m) * 28 + 16));
        _280.ny = asfloat(_273.Load((lane.z + m) * 28 + 20));
        _280.nz = asfloat(_273.Load((lane.z + m) * 28 + 24));
        position += (float3(_280.px, _280.py, _280.pz) * asfloat(_302.Load(_280.shape * 4 + 0)));
        if (_254)
        {
            normal += (float3(_280.nx, _280.ny, _280.nz) * asfloat(_302.Load(_280.shape * 4 + 0)));
        }
    }
    if (lane.y == 0u)
    {
        return;
    }
    float3 blended_position = 0.0f.xxx;
    float3 blended_normal = 0.0f.xxx;
    float3 blended_tangent = 0.0f.xxx;
    float total = 0.0f;
    for (uint i = 0u; i < lane.y; i++)
    {
        InfluenceEntry _369;
        _369.entry = _362.Load((lane.x + i) * 8 + 0);
        _369.weight = asfloat(_362.Load((lane.x + i) * 8 + 4));
        PaletteEntry _384;
        _384.r0 = asfloat(_379.Load4(_369.entry * 48 + 0));
        _384.r1 = asfloat(_379.Load4(_369.entry * 48 + 16));
        _384.r2 = asfloat(_379.Load4(_369.entry * 48 + 32));
        PaletteEntry _588 = { _384.r0, _384.r1, _384.r2 };
        PaletteEntry param = _588;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _369.weight);
        PaletteEntry param_2 = _588;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _369.weight);
        PaletteEntry param_4 = _588;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _369.weight);
        total += _369.weight;
    }
    if (total <= 0.0f)
    {
        return;
    }
    if (abs(total - 1.0f) > 9.9999999747524270787835121154785e-07f)
    {
        float _441 = 1.0f / total;
        blended_position *= _441;
        blended_normal *= _441;
        blended_tangent *= _441;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

void vert_main()
{
    float3 position = in_position;
    uint param = in_normal;
    uint param_1 = in_tangent;
    float3 normal = unpack_normal(param, param_1);
    uint param_2 = in_tangent;
    float4 _470 = unpack_tangent(param_2);
    float3 tangent = _470.xyz;
    bool _481 = su_camera_position.w > 0.5f;
    bool _488;
    if (_481)
    {
        _488 = (in_tangent & 536870912u) != 0u;
    }
    else
    {
        _488 = _481;
    }
    if (_488)
    {
        uint param_3 = uint(gl_VertexIndex);
        uint4 param_4 = deform_lane(param_3);
        float3 param_5 = position;
        float3 param_6 = normal;
        float3 param_7 = tangent;
        apply_deform(param_4, param_5, param_6, param_7);
        position = param_5;
        normal = param_6;
        tangent = param_7;
        float _511 = dot(param_6, param_6);
        if (_511 > 9.9999999600419720025001879548654e-13f)
        {
            normal *= rsqrt(_511);
        }
        float _523 = dot(tangent, tangent);
        if (_523 > 9.9999999600419720025001879548654e-13f)
        {
            tangent *= rsqrt(_523);
        }
    }
    gl_Position = mul(float4(position, 1.0f), su_view_projection);
    v_normal = normal;
    v_uv = in_uv;
    v_color = in_color;
    v_world_position = position;
    v_tangent = float4(tangent, _470.w);
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_VertexIndex = int(stage_input.gl_VertexIndex);
    in_position = stage_input.in_position;
    in_normal = stage_input.in_normal;
    in_tangent = stage_input.in_tangent;
    in_uv = stage_input.in_uv;
    in_color = stage_input.in_color;
    vert_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_Position = gl_Position;
    stage_output.v_normal = v_normal;
    stage_output.v_uv = v_uv;
    stage_output.v_color = v_color;
    stage_output.v_world_position = v_world_position;
    stage_output.v_tangent = v_tangent;
    return stage_output;
}
