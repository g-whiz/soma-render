import soma.constants;
import soma.direction;
import soma.random;
__exported import soma.color;

public static const float FARTHEST = 3.40282347e38;

static const float VISIBLE_PART_OF_DISTANCE = 1.0 - 1.0e-4;

public float beforeLight(float distance)
{
    return VISIBLE_PART_OF_DISTANCE * distance;
}

public struct LightSample
{
    public float3 incoming;
    public float distance;
    public float pdf;
    public bool isDelta;
}

public interface ILightSampler<C : IColor>
{
    uint choose(float3 position, inout uint random);
    float choicePdf(uint light, float3 position);
    LightSample sample(uint light, float3 position, uint4 random);
    float pdf(uint light, float3 position, float3 direction);
    C emission(uint light, float3 direction, C.Domain domain);
}

public struct LightHit
{
    public bool isFound;
    public float distance;
}

struct SphereLight
{
    float3 center;
    float radius;

    float haversine(float3 position)
    {
        float3 offset = center - position;
        float ratio = radius * radius / dot(offset, offset);
        return ratio < 1.0 ? 0.5 * ratio / (1.0 + sqrt(1.0 - ratio)) : 0.0;
    }

    LightHit intersect(float3 origin, float3 direction)
    {
        float3 offset = center - origin;
        float along = dot(offset, direction);
        float3 across = offset - along * direction;
        float remainder = radius * radius - dot(across, across);
        LightHit hit;
        hit.distance = along - sqrt(max(remainder, 0.0));
        hit.isFound = haversine(origin) > 0.0 && along > 0.0 && remainder >= 0.0;
        return hit;
    }
}

struct RectangleLight
{
    float3 center;
    float3 edge1;
    float3 edge2;
    float3 normal;
    float area;

    float pdf(float3 direction, float distance)
    {
        float cosine = -dot(direction, normal);
        return cosine > 0.0 ? distance * distance / (cosine * area) : 0.0;
    }

    LightHit intersect(float3 origin, float3 direction)
    {
        float cosine = -dot(direction, normal);
        float height = dot(origin - center, normal);
        LightHit hit = {};
        if (!(cosine > 0.0 && height > 0.0))
            return hit;
        hit.distance = height / cosine;
        float3 inPlane = origin - center + hit.distance * direction;
        float along1 = dot(cross(inPlane, edge2), normal);
        float along2 = dot(cross(edge1, inPlane), normal);
        hit.isFound = abs(along1) <= 0.5 * area && abs(along2) <= 0.5 * area;
        return hit;
    }
}

struct DistantLight
{
    float haversine;
    float3 towards;

    bool covers(float3 direction)
    {
        float3 chord = direction - towards;
        return haversine >= 1.0
            || (haversine > 0.0 && 0.25 * dot(chord, chord) <= haversine);
    }
}

float sineSquared(float angle)
{
    float sine = sin(angle);
    return sine * sine;
}

struct DomeLight
{
    uint firstTexel;
    uint firstRow;
    uint2 size;
    float3x3 axes;

    float2 placeInImage(float3 direction)
    {
        float3 local = mul(axes, direction);
        float across = length(local.xz);
        float longitude = across > 0.0 ? atan2(local.x, local.z) : 0.0;
        return float2(0.5 - longitude / (2.0 * PI), atan2(across, local.y) / PI);
    }

    uint2 texelAround(float3 direction)
    {
        return min(uint2(placeInImage(direction) * float2(size)), size - 1);
    }

    bool isInLowerHalf(uint row)
    {
        return 2 * row >= size.y;
    }

    uint rowFromNearerPole(uint row)
    {
        return isInLowerHalf(row) ? size.y - 1 - row : row;
    }

    float solidAngle(uint row)
    {
        float height = PI / float(size.y);
        float middle = (float(rowFromNearerPole(row)) + 0.5) * height;
        return 4.0 * PI / float(size.x) * sin(middle) * sin(0.5 * height);
    }

    float3 directionInTexel(uint2 texel, float2 random)
    {
        float halfHeight = 0.5 * PI / float(size.y);
        float edge = float(rowFromNearerPole(texel.y));
        float haversine = lerp(
            sineSquared(edge * halfHeight),
            sineSquared((edge + 1.0) * halfHeight),
            random.y);
        float across = 2.0 * sqrt(haversine * (1.0 - haversine));
        float up = 1.0 - 2.0 * haversine;
        float longitude = 2.0 * PI * (0.5 - (float(texel.x) + random.x) / float(size.x));
        float3 local = float3(
            across * sin(longitude),
            isInLowerHalf(texel.y) ? -up : up,
            across * cos(longitude));
        return normalize(mul(local, axes));
    }
}

public struct LightTable
{
    public StructuredBuffer<float4> records;
    public uint count;
    public StructuredBuffer<uint4> domes;
    public StructuredBuffer<float4> domeTexels;
    public StructuredBuffer<uint> domeRows;
    public StructuredBuffer<uint> domeColumns;

    float4 element(uint light, uint index)
    {
        return records[LIGHT_ELEMENTS * light + index];
    }

    float kind(uint light)
    {
        return element(light, 0).w;
    }

    SphereLight sphere(uint light)
    {
        return { element(light, 0).xyz, element(light, 1).x };
    }

    RectangleLight rectangle(uint light)
    {
        float4 facing = element(light, 3);
        return {
            element(light, 0).xyz,
            element(light, 1).xyz,
            element(light, 2).xyz,
            facing.xyz,
            facing.w,
        };
    }

    DistantLight distant(uint light)
    {
        return { element(light, 0).x, element(light, 1).xyz };
    }

    DomeLight dome(uint light)
    {
        uint4 image = domes[uint(element(light, 0).x)];
        return {
            image.x,
            image.y,
            image.zw,
            float3x3(element(light, 1).xyz, element(light, 2).xyz, element(light, 3).xyz),
        };
    }

    float domeDensity(DomeLight dome, uint2 texel)
    {
        uint row = shareOf(domeRows, dome.firstRow, texel.y);
        uint column = shareOf(domeColumns, dome.firstTexel + texel.y * dome.size.x, texel.x);
        return (float(row) * DOME_UNIT) * (float(column) * DOME_UNIT) / dome.solidAngle(texel.y);
    }

    uint2 chooseDomeTexel(DomeLight dome, uint2 random)
    {
        uint row = chooseShare(domeRows, dome.firstRow, dome.size.y, random.x);
        uint firstTexel = dome.firstTexel + row * dome.size.x;
        return uint2(chooseShare(domeColumns, firstTexel, dome.size.x, random.y), row);
    }

    C domeTexel<C : IColor>(DomeLight dome, uint2 texel, C.Domain domain)
    {
        float4 stored = domeTexels[dome.firstTexel + texel.y * dome.size.x + texel.x];
        SpectrumRecord spectrum = { stored, float4(stored.xyz, NO_ILLUMINANT) };
        return C.evaluate(spectrum, domain);
    }

    C domeImage<C : IColor>(DomeLight dome, float3 direction, C.Domain domain)
    {
        float2 place = dome.placeInImage(direction) * float2(dome.size) - 0.5;
        float2 corner = floor(place);
        float2 along = place - corner;
        uint2 low = uint2(
            corner.x < 0.0 ? dome.size.x - 1 : min(uint(corner.x), dome.size.x - 1),
            uint(max(corner.y, 0.0)));
        uint2 high = uint2(
            low.x + 1 == dome.size.x ? 0 : low.x + 1,
            corner.y < 0.0 ? 0 : min(low.y + 1, dome.size.y - 1));
        C top = domeTexel<C>(dome, low, domain).scaled(1.0 - along.x)
            .plus(domeTexel<C>(dome, uint2(high.x, low.y), domain).scaled(along.x));
        C bottom = domeTexel<C>(dome, uint2(low.x, high.y), domain).scaled(1.0 - along.x)
            .plus(domeTexel<C>(dome, high, domain).scaled(along.x));
        return top.scaled(1.0 - along.y).plus(bottom.scaled(along.y));
    }

    SpectrumRecord emission(uint light)
    {
        return { element(light, 4), element(light, 5) };
    }
}

uint shareOf(StructuredBuffer<uint> sums, uint first, uint index)
{
    return sums[first + index] - (index > 0 ? sums[first + index - 1] : 0);
}

uint chooseShare(StructuredBuffer<uint> sums, uint first, uint count, uint random)
{
    uint number = random >> 1;
    uint low = 0;
    uint high = count - 1;
    while (low < high)
    {
        uint middle = (low + high) / 2;
        if (sums[first + middle] > number)
            high = middle;
        else
            low = middle + 1;
    }
    return low;
}

public struct UniformLights<C : IColor> : ILightSampler<C>
{
    public LightTable table;

    public C emission(uint light, float3 direction, C.Domain domain)
    {
        C emission = C.evaluate(table.emission(light), domain);
        if (table.kind(light) != DOME_LIGHT)
            return emission;
        return emission.times(table.domeImage<C>(table.dome(light), direction, domain));
    }

    public uint choose(float3 position, inout uint random)
    {
        return chooseIndex(table.count, random);
    }

    public float choicePdf(uint light, float3 position)
    {
        return 1.0 / float(table.count);
    }

    public LightSample sample(uint light, float3 position, uint4 random)
    {
        float2 numbers = unitNumbers(random).xy;
        float kind = table.kind(light);
        LightSample result;
        result.isDelta = false;
        if (kind == SPHERE_LIGHT)
        {
            SphereLight sphere = table.sphere(light);
            float haversine = sphere.haversine(position);
            float3 axis = normalize(sphere.center - position);
            result.incoming = directionInCone(axis, haversine, numbers);
            result.distance = sphere.intersect(position, result.incoming).distance;
            result.pdf = haversine > 0.0 ? 1.0 / solidAngleOfCone(haversine) : 0.0;
        }
        else if (kind == RECTANGLE_LIGHT)
        {
            RectangleLight rectangle = table.rectangle(light);
            float2 place = numbers - 0.5;
            float3 offset = rectangle.center - position + place.x * rectangle.edge1
                + place.y * rectangle.edge2;
            result.distance = length(offset);
            result.incoming = offset / result.distance;
            result.pdf = rectangle.pdf(result.incoming, result.distance);
        }
        else if (kind == DOME_LIGHT)
        {
            DomeLight dome = table.dome(light);
            uint2 texel = table.chooseDomeTexel(dome, random.xy);
            result.incoming = dome.directionInTexel(texel, unitNumbers(random).zw);
            result.distance = FARTHEST;
            result.pdf = table.domeDensity(dome, texel);
        }
        else
        {
            DistantLight distant = table.distant(light);
            result.isDelta = distant.haversine == 0.0;
            result.distance = FARTHEST;
            result.incoming = result.isDelta
                ? distant.towards
                : directionInCone(distant.towards, distant.haversine, numbers);
            result.pdf = result.isDelta ? 1.0 : 1.0 / solidAngleOfCone(distant.haversine);
        }
        return result;
    }

    public float pdf(uint light, float3 position, float3 direction)
    {
        float kind = table.kind(light);
        if (kind == SPHERE_LIGHT)
        {
            SphereLight sphere = table.sphere(light);
            return sphere.intersect(position, direction).isFound
                ? 1.0 / solidAngleOfCone(sphere.haversine(position))
                : 0.0;
        }
        if (kind == RECTANGLE_LIGHT)
        {
            RectangleLight rectangle = table.rectangle(light);
            LightHit hit = rectangle.intersect(position, direction);
            return hit.isFound ? rectangle.pdf(direction, hit.distance) : 0.0;
        }
        if (kind == DOME_LIGHT)
        {
            DomeLight dome = table.dome(light);
            return table.domeDensity(dome, dome.texelAround(direction));
        }
        DistantLight distant = table.distant(light);
        return distant.covers(direction) ? 1.0 / solidAngleOfCone(distant.haversine) : 0.0;
    }

    public LightHit intersect(uint light, float3 origin, float3 direction)
    {
        float kind = table.kind(light);
        if (kind == SPHERE_LIGHT)
            return table.sphere(light).intersect(origin, direction);
        if (kind == RECTANGLE_LIGHT)
            return table.rectangle(light).intersect(origin, direction);
        if (kind == DOME_LIGHT)
            return { true, FARTHEST };
        return { table.distant(light).covers(direction), FARTHEST };
    }
}
