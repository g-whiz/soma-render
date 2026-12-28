import soma.constants;

struct Cell
{
    uint first;
    float fraction;
}

Cell cell(float position, uint entries)
{
    float scaled = position * float(entries - 1);
    Cell cell;
    cell.first = min(uint(scaled), entries - 2);
    cell.fraction = scaled - float(cell.first);
    return cell;
}

struct SurfaceCell
{
    Cell alongRoughness;
    Cell alongIndex;

    static SurfaceCell around(float roughness, float indexTerm)
    {
        SurfaceCell surface;
        surface.alongRoughness = cell(roughness, ALBEDO_ROUGHNESSES);
        surface.alongIndex = cell(sqrt(sqrt(indexTerm)), ALBEDO_INDICES);
        return surface;
    }

    uint row(uint corner)
    {
        uint plane = alongIndex.first + corner / 2;
        return ALBEDO_ROUGHNESSES * plane + alongRoughness.first + corner % 2;
    }

    float mixed(float4 corners)
    {
        float2 planes = lerp(corners.xz, corners.yw, alongRoughness.fraction);
        return lerp(planes.x, planes.y, alongIndex.fraction);
    }
}

float interpolated(
    StructuredBuffer<float> table, uint first, float cosine, SurfaceCell surface)
{
    Cell alongCosine = cell(sqrt(cosine), ALBEDO_COSINES);
    float4 corners;
    for (uint corner = 0; corner < 4; corner++)
    {
        uint entry = first + ALBEDO_COSINES * surface.row(corner) + alongCosine.first;
        corners[corner] = lerp(table[entry], table[entry + 1], alongCosine.fraction);
    }
    return surface.mixed(corners);
}

float interpolated(StructuredBuffer<float> table, uint first, SurfaceCell surface)
{
    float4 corners;
    for (uint corner = 0; corner < 4; corner++)
        corners[corner] = table[first + surface.row(corner)];
    return surface.mixed(corners);
}

public struct SpecularAlbedo
{
    public StructuredBuffer<float> directional;
    public StructuredBuffer<float> diffuseIntegral;
    public StructuredBuffer<float> lost;
    public StructuredBuffer<float> lostIntegral;

    public float directionalAt(float cosine, float roughness, float indexTerm)
    {
        return interpolated(directional, 0, cosine, SurfaceCell.around(roughness, indexTerm));
    }

    public float diffuseIntegralAt(float roughness, float indexTerm)
    {
        return interpolated(diffuseIntegral, 0, SurfaceCell.around(roughness, indexTerm));
    }

    public float lostAt(bool isOutside, float cosine, float roughness, float indexTerm)
    {
        uint first = isOutside ? 0 : ALBEDO_COSINES * ALBEDO_ROUGHNESSES * ALBEDO_INDICES;
        return interpolated(lost, first, cosine, SurfaceCell.around(roughness, indexTerm));
    }

    public float lostIntegralAt(bool isOutside, float roughness, float indexTerm)
    {
        uint first = isOutside ? 0 : ALBEDO_ROUGHNESSES * ALBEDO_INDICES;
        return interpolated(lostIntegral, first, SurfaceCell.around(roughness, indexTerm));
    }
}
