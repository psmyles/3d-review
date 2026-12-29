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

static const float2 _429[6] = { float2(0.0f, -1.0f), float2(1.0f, -1.0f), 1.0f.xx, float2(0.0f, -1.0f), 1.0f.xx, float2(0.0f, 1.0f) };

ByteAddressBuffer _63 : register(t6);
ByteAddressBuffer _159 : register(t2);
ByteAddressBuffer _191 : register(t3);
ByteAddressBuffer _254 : register(t0);
ByteAddressBuffer _271 : register(t1);
ByteAddressBuffer _353 : register(t4);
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

cbuffer line_params : register(b3)
{
    float4 lu_params : packoffset(c0);
    float4 lu_dense : packoffset(c1);
};

ByteAddressBuffer _702 : register(t5);

static float4 gl_Position;
static int gl_VertexIndex;
static float4 v_line;
static float4 v_color;

struct SPIRV_Cross_Input
{
    uint gl_VertexIndex : SV_VertexID;
};

struct SPIRV_Cross_Output
{
    noperspective float4 v_line : TEXCOORD0;
    float4 v_color : TEXCOORD1;
    float4 gl_Position : SV_Position;
};

uint4 deform_lane(uint vertex)
{
    DeformLane _69;
    _69.influence_first = _63.Load(vertex * 16 + 0);
    _69.influence_count = _63.Load(vertex * 16 + 4);
    _69.morph_first = _63.Load(vertex * 16 + 8);
    _69.morph_count = _63.Load(vertex * 16 + 12);
    return uint4(_69.influence_first, _69.influence_count, _69.morph_first, _69.morph_count);
}

float3 palette_point(PaletteEntry m, float3 p)
{
    float4 _98 = float4(p, 1.0f);
    return float3(dot(m.r0, _98), dot(m.r1, _98), dot(m.r2, _98));
}

float3 palette_direction(PaletteEntry m, float3 v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

void apply_deform(uint4 lane, inout float3 position, inout float3 normal, inout float3 tangent)
{
    bool _139 = dot(normal, normal) > 9.9999999600419720025001879548654e-13f;
    for (uint m = 0u; m < lane.w; m++)
    {
        MorphEntry _167;
        _167.shape = _159.Load((lane.z + m) * 28 + 0);
        _167.px = asfloat(_159.Load((lane.z + m) * 28 + 4));
        _167.py = asfloat(_159.Load((lane.z + m) * 28 + 8));
        _167.pz = asfloat(_159.Load((lane.z + m) * 28 + 12));
        _167.nx = asfloat(_159.Load((lane.z + m) * 28 + 16));
        _167.ny = asfloat(_159.Load((lane.z + m) * 28 + 20));
        _167.nz = asfloat(_159.Load((lane.z + m) * 28 + 24));
        position += (float3(_167.px, _167.py, _167.pz) * asfloat(_191.Load(_167.shape * 4 + 0)));
        if (_139)
        {
            normal += (float3(_167.nx, _167.ny, _167.nz) * asfloat(_191.Load(_167.shape * 4 + 0)));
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
        InfluenceEntry _261;
        _261.entry = _254.Load((lane.x + i) * 8 + 0);
        _261.weight = asfloat(_254.Load((lane.x + i) * 8 + 4));
        PaletteEntry _276;
        _276.r0 = asfloat(_271.Load4(_261.entry * 48 + 0));
        _276.r1 = asfloat(_271.Load4(_261.entry * 48 + 16));
        _276.r2 = asfloat(_271.Load4(_261.entry * 48 + 32));
        PaletteEntry _773 = { _276.r0, _276.r1, _276.r2 };
        PaletteEntry param = _773;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _261.weight);
        PaletteEntry param_2 = _773;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _261.weight);
        PaletteEntry param_4 = _773;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _261.weight);
        total += _261.weight;
    }
    if (total <= 0.0f)
    {
        return;
    }
    if (abs(total - 1.0f) > 9.9999999747524270787835121154785e-07f)
    {
        float _333 = 1.0f / total;
        blended_position *= _333;
        blended_normal *= _333;
        blended_tangent *= _333;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

float3 line_corner_position(uint vertex)
{
    LineVertex _357;
    _357.px = asfloat(_353.Load(vertex * 32 + 0));
    _357.py = asfloat(_353.Load(vertex * 32 + 4));
    _357.pz = asfloat(_353.Load(vertex * 32 + 8));
    _357.normal = _353.Load(vertex * 32 + 12);
    _357.u = asfloat(_353.Load(vertex * 32 + 16));
    _357.v = asfloat(_353.Load(vertex * 32 + 20));
    _357.tangent = _353.Load(vertex * 32 + 24);
    _357.color = _353.Load(vertex * 32 + 28);
    float3 position = float3(_357.px, _357.py, _357.pz);
    bool _390 = su_camera_position.w > 0.5f;
    bool _398;
    if (_390)
    {
        _398 = (_357.tangent & 536870912u) != 0u;
    }
    else
    {
        _398 = _390;
    }
    if (_398)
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

float2 line_quad_corner(uint corner_index)
{
    return _429[corner_index];
}

void emit_line_quad(inout float4 first, inout float4 second, uint corner_index)
{
    uint param = corner_index;
    float2 _439 = line_quad_corner(param);
    float _442 = first.w;
    float _444 = first.z;
    float _445 = _442 - _444;
    float _451 = second.w - second.z;
    bool _453 = _445 < 0.0f;
    bool _455 = _451 < 0.0f;
    if (_453 && _455)
    {
        gl_Position = float4(2.0f, 2.0f, 2.0f, 1.0f);
        v_line = 0.0f.xxxx;
        return;
    }
    if (_453)
    {
        first = lerp(first, second, (_445 / (_445 - _451)).xxxx);
    }
    else
    {
        if (_455)
        {
            second = lerp(second, first, (_451 / (_451 - _445)).xxxx);
        }
    }
    float2 _505 = lu_params.xy * 0.5f;
    float2 _527 = ((second.xy / second.w.xx) * _505) - ((first.xy / first.w.xx) * _505);
    float _530 = length(_527);
    float2 _535;
    if (_530 > 9.9999997473787516355514526367188e-05f)
    {
        _535 = _527 / _530.xx;
    }
    else
    {
        _535 = float2(1.0f, 0.0f);
    }
    float _555 = 0.5f * lu_params.z;
    float _558 = max(_555, 0.5f);
    float _559 = _558 + 0.5f;
    float _562 = _439.x;
    bool _568 = _562 < 0.5f;
    bool4 _572 = _568.xxxx;
    float4 _573 = float4(_572.x ? first.x : second.x, _572.y ? first.y : second.y, _572.z ? first.z : second.z, _572.w ? first.w : second.w);
    float _579 = _439.y * _559;
    float2 _595 = _573.xy + ((((float2(-_535.y, _535.x) * _579) + (_535 * (((_562 * 2.0f) - 1.0f) * _559))) / _505) * _573.w);
    float4 _797 = _573;
    _797.x = _595.x;
    _797.y = _595.y;
    gl_Position = _797;
    float _609;
    if (_568)
    {
        _609 = (-0.5f) - _558;
    }
    else
    {
        _609 = _530 + _559;
    }
    v_line = float4(_579, _609, _530, _555);
}

void thin_dense_edges(uint edge)
{
    float _629 = v_line.z / max(lu_params.z, 1.0f);
    if (lu_dense.x > 0.0f)
    {
        float _640 = min(_629 / lu_dense.x, 1.0f);
        v_color.w *= (_640 * _640);
    }
    float _652 = _629 * 1.85185182094573974609375f;
    float _657 = clamp(_652 * _652, 0.25f, 1.0f);
    if (_657 >= 1.0f)
    {
        return;
    }
    if ((float(edge * 2654435769u) * 2.3283064365386962890625e-10f) >= _657)
    {
        gl_Position = float4(2.0f, 2.0f, 2.0f, 1.0f);
        return;
    }
    v_color.w = 1.0f - pow(max(1.0f - v_color.w, 0.0f), 1.0f / _657);
}

void vert_main()
{
    uint _690 = uint(gl_VertexIndex);
    uint _693 = _690 / 6u;
    uint _704 = 2u * _693;
    uint param = _702.Load(_704 * 4 + 0);
    uint param_1 = _702.Load((_704 + 1u) * 4 + 0);
    float4 param_2 = mul(float4(line_corner_position(param), 1.0f), su_view_projection);
    float4 param_3 = mul(float4(line_corner_position(param_1), 1.0f), su_view_projection);
    uint param_4 = _690 - (_693 * 6u);
    emit_line_quad(param_2, param_3, param_4);
    v_color = su_selection_color;
    v_color.w *= lu_params.w;
    uint param_5 = _693;
    thin_dense_edges(param_5);
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_VertexIndex = int(stage_input.gl_VertexIndex);
    vert_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_Position = gl_Position;
    stage_output.v_line = v_line;
    stage_output.v_color = v_color;
    return stage_output;
}
