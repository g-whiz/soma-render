import soma.constants;
__exported import soma.spectrum;

public struct SpectrumRecord
{
    public float4 coefficients;
    public float4 rgb;
}

/// One number for each index of refraction that a colour has.
public interface INumbers
{
    static const int COUNT;
    static This constant(float number);
    float at(int index);
    [mutating] void set(int index, float number);
}

public struct Numbers<let SIZE : int> : INumbers
{
    public static const int COUNT = SIZE;

    float numbers[SIZE];

    public static This constant(float number)
    {
        This result;
        for (int index = 0; index < SIZE; index++)
            result.numbers[index] = number;
        return result;
    }

    public float at(int index)
    {
        return numbers[index];
    }

    [mutating]
    public void set(int index, float number)
    {
        numbers[index] = number;
    }
}

public interface IColor
{
    associatedtype Domain;
    associatedtype Indices : INumbers;
    static Domain sampleDomain(float random);
    static This constant(float value);
    static This evaluate(SpectrumRecord spectrum, Domain domain);

    /// The colour of a surface whose reflectance at each wavelength is
    /// `spectrum`, from 0 to 1.
    ///
    /// Use it for what a surface does to light, such as the reflectance in a
    /// texture. A reflectance of 1 at every wavelength is white.
    ///
    /// `Rgb` samples `spectrum` every 5 nm under daylight (D65) at each
    /// call, which misses narrower features, and limits each component to the
    /// range from 0 to 1.
    static This evaluateReflectance<S : ISpectrum>(S spectrum, Domain domain);

    /// The colour of a light that emits `spectrum`.
    ///
    /// Use it for light, which no illuminant colours. The same power at every
    /// wavelength is a reddish white. Multiply the spectrum by
    /// `DaylightSpectrum` for a white light.
    ///
    /// `Rgb` samples `spectrum` every 5 nm at each call, which misses
    /// narrower features, and sets negative components to 0.
    static This evaluateEmission<S : ISpectrum>(S spectrum, Domain domain);

    static Indices refractiveIndices(float index, float dispersion, Domain domain);

    /// The colour whose components each have the number of their index of
    /// refraction. Components that share an index are equal.
    static This ofIndices(Indices numbers);

    static float3 toWorkingRgb(This value, Domain domain);
    This plus(This other);
    This times(This other);
    This dividedBy(This other);
    This scaled(float factor);
    This saturated();
    This raisedTo(float exponent);
    This keepHero();
    float hero();
    float mean();
    float largest();
    static This load(RWStructuredBuffer<float4> buffer, uint slot);
    void store(RWStructuredBuffer<float4> buffer, uint slot);
}

static const float INDEX_WAVELENGTH = 587.6;
static const float SHORT_INDEX_WAVELENGTH = 486.1;
static const float LONG_INDEX_WAVELENGTH = 656.3;

float dispersedIndex(float index, float dispersion, float wavelength)
{
    static const float SHORT_RATIO = INDEX_WAVELENGTH / SHORT_INDEX_WAVELENGTH;
    static const float LONG_RATIO = INDEX_WAVELENGTH / LONG_INDEX_WAVELENGTH;
    static const float RANGE = SHORT_RATIO * SHORT_RATIO - LONG_RATIO * LONG_RATIO;
    float ratio = INDEX_WAVELENGTH / wavelength;
    float place = (ratio - 1.0) * (ratio + 1.0) / RANGE;
    return max(1.0, index + (index - 1.0) * dispersion * place);
}

float power(float base, float exponent)
{
    if (exponent == 0.0 || base >= 1.0)
        return 1.0;
    return base > 0.0 ? exp(exponent * log(base)) : 0.0;
}

float sampledWavelength(int index)
{
    return SHORTEST_WAVELENGTH + DAYLIGHT_SPACING * float(index);
}

public struct Rgb : IColor
{
    public struct Domain
    {
    }

    public typealias Indices = Numbers<1>;

    public float3 value;

    static Rgb of(float3 value)
    {
        Rgb color;
        color.value = value;
        return color;
    }

    public static Domain sampleDomain(float random)
    {
        return {};
    }

    public static Rgb constant(float value)
    {
        return of(float3(value));
    }

    public static Rgb evaluate(SpectrumRecord spectrum, Domain domain)
    {
        return of(spectrum.rgb.xyz);
    }

    public static Rgb evaluateReflectance<S : ISpectrum>(S spectrum, Domain domain)
    {
        float3 sum = float3(0.0);
        for (int index = 0; index < DAYLIGHT_SAMPLES; index++)
            sum += spectrum.at(sampledWavelength(index)) * REFLECTANCE_WEIGHTS[index];
        return of(saturate(sum));
    }

    public static Rgb evaluateEmission<S : ISpectrum>(S spectrum, Domain domain)
    {
        float3 sum = float3(0.0);
        for (int index = 0; index < DAYLIGHT_SAMPLES; index++)
            sum += spectrum.at(sampledWavelength(index)) * EMISSION_WEIGHTS[index];
        return of(max(sum, float3(0.0)));
    }

    public static Indices refractiveIndices(float index, float dispersion, Domain domain)
    {
        return Indices.constant(index);
    }

    public static Rgb ofIndices(Indices numbers)
    {
        return constant(numbers.at(0));
    }

    public static float3 toWorkingRgb(Rgb value, Domain domain)
    {
        return value.value;
    }

    public Rgb plus(Rgb other)
    {
        return of(value + other.value);
    }

    public Rgb times(Rgb other)
    {
        return of(value * other.value);
    }

    public Rgb dividedBy(Rgb other)
    {
        return of(value / other.value);
    }

    public Rgb scaled(float factor)
    {
        return of(factor * value);
    }

    public Rgb saturated()
    {
        return of(saturate(value));
    }

    public Rgb raisedTo(float exponent)
    {
        return of(float3(
            power(value.x, exponent), power(value.y, exponent), power(value.z, exponent)));
    }

    public Rgb keepHero()
    {
        return this;
    }

    public float hero()
    {
        return value.x;
    }

    public float mean()
    {
        return (value.x + value.y + value.z) / 3.0;
    }

    public float largest()
    {
        return max(value.x, max(value.y, value.z));
    }

    public static Rgb load(RWStructuredBuffer<float4> buffer, uint slot)
    {
        return of(buffer[slot].xyz);
    }

    public void store(RWStructuredBuffer<float4> buffer, uint slot)
    {
        buffer[slot] = float4(value, 0.0);
    }
}

float3 colorMatching(float wavelength)
{
    return float3(
        X_LOBES[0].at(wavelength) + X_LOBES[1].at(wavelength) + X_LOBES[2].at(wavelength),
        Y_LOBES[0].at(wavelength) + Y_LOBES[1].at(wavelength),
        Z_LOBES[0].at(wavelength) + Z_LOBES[1].at(wavelength));
}

float valueAt(SpectrumRecord spectrum, float wavelength)
{
    SigmoidSpectrum shape = {spectrum.coefficients.xyz};
    float value = spectrum.coefficients.w * shape.at(wavelength);
    float illuminant = spectrum.rgb.w;
    if (illuminant == NO_ILLUMINANT)
        return value;
    if (illuminant == DAYLIGHT_ILLUMINANT)
    {
        DaylightSpectrum daylight = {};
        return value * daylight.at(wavelength);
    }
    BlackbodySpectrum body = {illuminant};
    return value * body.at(wavelength);
}

public struct Spectral<let COUNT : int> : IColor
{
    public struct Domain
    {
        public float wavelengths[COUNT];
        public float densities[COUNT];
    }

    public typealias Indices = Numbers<COUNT>;
    static const int ELEMENTS = (COUNT + 3) / 4;

    float values[COUNT];

    public static Domain sampleDomain(float random)
    {
        float range = LONGEST_WAVELENGTH - SHORTEST_WAVELENGTH;
        Domain domain;
        for (int index = 0; index < COUNT; index++)
        {
            float position = frac(random + float(index) / float(COUNT));
            domain.wavelengths[index] = SHORTEST_WAVELENGTH + range * position;
            domain.densities[index] = 1.0 / range;
        }
        return domain;
    }

    public static This constant(float value)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = value;
        return color;
    }

    public static This evaluate(SpectrumRecord spectrum, Domain domain)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = valueAt(spectrum, domain.wavelengths[index]);
        return color;
    }

    public static This evaluateReflectance<S : ISpectrum>(S spectrum, Domain domain)
    {
        return evaluateEmission(spectrum, domain);
    }

    public static This evaluateEmission<S : ISpectrum>(S spectrum, Domain domain)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = spectrum.at(domain.wavelengths[index]);
        return color;
    }

    public static Indices refractiveIndices(float index, float dispersion, Domain domain)
    {
        Indices indices;
        for (int place = 0; place < COUNT; place++)
            indices.set(place, dispersedIndex(index, dispersion, domain.wavelengths[place]));
        return indices;
    }

    public static This ofIndices(Indices numbers)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = numbers.at(index);
        return color;
    }

    public static float3 toWorkingRgb(This value, Domain domain)
    {
        float3 xyz = float3(0.0);
        for (int index = 0; index < COUNT; index++)
            xyz += value.values[index] / domain.densities[index]
                * colorMatching(domain.wavelengths[index]);
        return mul(XYZ_TO_RGB, xyz / float(COUNT));
    }

    public This plus(This other)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = values[index] + other.values[index];
        return color;
    }

    public This times(This other)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = values[index] * other.values[index];
        return color;
    }

    public This dividedBy(This other)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = values[index] / other.values[index];
        return color;
    }

    public This scaled(float factor)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = factor * values[index];
        return color;
    }

    public This saturated()
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = saturate(values[index]);
        return color;
    }

    public This raisedTo(float exponent)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = power(values[index], exponent);
        return color;
    }

    public This keepHero()
    {
        This color = constant(0.0);
        color.values[0] = values[0];
        return color;
    }

    public float hero()
    {
        return values[0];
    }

    public float mean()
    {
        float sum = 0.0;
        for (int index = 0; index < COUNT; index++)
            sum += values[index];
        return sum / float(COUNT);
    }

    public float largest()
    {
        float result = values[0];
        for (int index = 1; index < COUNT; index++)
            result = max(result, values[index]);
        return result;
    }

    public static This load(RWStructuredBuffer<float4> buffer, uint slot)
    {
        This color;
        for (int index = 0; index < COUNT; index++)
            color.values[index] = buffer[ELEMENTS * slot + index / 4][index % 4];
        return color;
    }

    public void store(RWStructuredBuffer<float4> buffer, uint slot)
    {
        for (int element = 0; element < ELEMENTS; element++)
        {
            float4 packed = float4(0.0);
            for (int part = 0; part < 4 && 4 * element + part < COUNT; part++)
                packed[part] = values[4 * element + part];
            buffer[ELEMENTS * slot + element] = packed;
        }
    }
}
