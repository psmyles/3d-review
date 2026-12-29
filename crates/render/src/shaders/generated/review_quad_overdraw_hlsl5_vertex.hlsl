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

struct LineIndex
{
    uint index;
};

ByteAddressBuffer _47 : register(t6);
ByteAddressBuffer _144 : register(t2);
ByteAddressBuffer _176 : register(t3);
ByteAddressBuffer _239 : register(t0);
ByteAddressBuffer _256 : register(t1);
ByteAddressBuffer _338 : register(t4);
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

ByteAddressBuffer _421 : register(t5);

static float4 gl_Position;
static int gl_VertexIndex;
static float3 v_corner_a;
static float3 v_corner_b;
static float3 v_corner_c;

struct SPIRV_Cross_Input
{
    uint gl_VertexIndex : SV_VertexID;
};

struct SPIRV_Cross_Output
{
    nointerpolation float3 v_corner_a : TEXCOORD0;
    nointerpolation float3 v_corner_b : TEXCOORD1;
    nointerpolation float3 v_corner_c : TEXCOORD2;
    float4 gl_Position : SV_Position;
};

uint4 deform_lane(uint vertex)
{
    DeformLane _53;
    _53.influence_first = _47.Load(vertex * 16 + 0);
    _53.influence_count = _47.Load(vertex * 16 + 4);
    _53.morph_first = _47.Load(vertex * 16 + 8);
    _53.morph_count = _47.Load(vertex * 16 + 12);
    return uint4(_53.influence_first, _53.influence_count, _53.morph_first, _53.morph_count);
}

float3 palette_point(PaletteEntry m, float3 p)
{
    float4 _83 = float4(p, 1.0f);
    return float3(dot(m.r0, _83), dot(m.r1, _83), dot(m.r2, _83));
}

float3 palette_direction(PaletteEntry m, float3 v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

void apply_deform(uint4 lane, inout float3 position, inout float3 normal, inout float3 tangent)
{
    bool _124 = dot(normal, normal) > 9.9999999600419720025001879548654e-13f;
    for (uint m = 0u; m < lane.w; m++)
    {
        MorphEntry _152;
        _152.shape = _144.Load((lane.z + m) * 28 + 0);
        _152.px = asfloat(_144.Load((lane.z + m) * 28 + 4));
        _152.py = asfloat(_144.Load((lane.z + m) * 28 + 8));
        _152.pz = asfloat(_144.Load((lane.z + m) * 28 + 12));
        _152.nx = asfloat(_144.Load((lane.z + m) * 28 + 16));
        _152.ny = asfloat(_144.Load((lane.z + m) * 28 + 20));
        _152.nz = asfloat(_144.Load((lane.z + m) * 28 + 24));
        position += (float3(_152.px, _152.py, _152.pz) * asfloat(_176.Load(_152.shape * 4 + 0)));
        if (_124)
        {
            normal += (float3(_152.nx, _152.ny, _152.nz) * asfloat(_176.Load(_152.shape * 4 + 0)));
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
        InfluenceEntry _246;
        _246.entry = _239.Load((lane.x + i) * 8 + 0);
        _246.weight = asfloat(_239.Load((lane.x + i) * 8 + 4));
        PaletteEntry _261;
        _261.r0 = asfloat(_256.Load4(_246.entry * 48 + 0));
        _261.r1 = asfloat(_256.Load4(_246.entry * 48 + 16));
        _261.r2 = asfloat(_256.Load4(_246.entry * 48 + 32));
        PaletteEntry _522 = { _261.r0, _261.r1, _261.r2 };
        PaletteEntry param = _522;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _246.weight);
        PaletteEntry param_2 = _522;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _246.weight);
        PaletteEntry param_4 = _522;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _246.weight);
        total += _246.weight;
    }
    if (total <= 0.0f)
    {
        return;
    }
    if (abs(total - 1.0f) > 9.9999999747524270787835121154785e-07f)
    {
        float _318 = 1.0f / total;
        blended_position *= _318;
        blended_normal *= _318;
        blended_tangent *= _318;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

float3 line_corner_position(uint vertex)
{
    LineVertex _342;
    _342.px = asfloat(_338.Load(vertex * 32 + 0));
    _342.py = asfloat(_338.Load(vertex * 32 + 4));
    _342.pz = asfloat(_338.Load(vertex * 32 + 8));
    _342.normal = _338.Load(vertex * 32 + 12);
    _342.u = asfloat(_338.Load(vertex * 32 + 16));
    _342.v = asfloat(_338.Load(vertex * 32 + 20));
    _342.tangent = _338.Load(vertex * 32 + 24);
    _342.color = _338.Load(vertex * 32 + 28);
    float3 position = float3(_342.px, _342.py, _342.pz);
    bool _375 = su_camera_position.w > 0.5f;
    bool _383;
    if (_375)
    {
        _383 = (_342.tangent & 536870912u) != 0u;
    }
    else
    {
        _383 = _375;
    }
    if (_383)
    {
        float3 normal = 0.0f.xxx;
        float3 tangent = 0.0f.xxx;
        uint param = vertex;
        uint4 param_1 = deform_lane(param);
        float3 param_2 = position;
        float3 param_3 = normal;
        float3 param_4 = tangent;
        apply_deform(param_1, param_2, param_3, param_4);
        position = param_2;
        normal = param_3;
        tangent = param_4;
    }
    return position;
}

void vert_main()
{
    uint _409 = uint(gl_VertexIndex);
    uint _412 = _409 / 3u;
    uint _423 = 3u * _412;
    uint param = _421.Load(_423 * 4 + 0);
    float4 _433 = mul(float4(line_corner_position(param), 1.0f), su_view_projection);
    uint param_1 = _421.Load((_423 + 1u) * 4 + 0);
    float4 _448 = mul(float4(line_corner_position(param_1), 1.0f), su_view_projection);
    uint param_2 = _421.Load((_423 + 2u) * 4 + 0);
    float4 _463 = mul(float4(line_corner_position(param_2), 1.0f), su_view_projection);
    uint _468 = _409 - (_412 * 3u);
    float4 _475;
    if (_468 == 0u)
    {
        _475 = _433;
    }
    else
    {
        bool4 _485 = (_468 == 1u).xxxx;
        _475 = float4(_485.x ? _448.x : _463.x, _485.y ? _448.y : _463.y, _485.z ? _448.z : _463.z, _485.w ? _448.w : _463.w);
    }
    gl_Position = _475;
    v_corner_a = _433.xyw;
    v_corner_b = _448.xyw;
    v_corner_c = _463.xyw;
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_VertexIndex = int(stage_input.gl_VertexIndex);
    vert_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_Position = gl_Position;
    stage_output.v_corner_a = v_corner_a;
    stage_output.v_corner_b = v_corner_b;
    stage_output.v_corner_c = v_corner_c;
    return stage_output;
}
