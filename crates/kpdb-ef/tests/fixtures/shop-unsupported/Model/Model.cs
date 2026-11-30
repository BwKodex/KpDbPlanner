#nullable enable
using System.Collections.Generic;
using System.ComponentModel.DataAnnotations.Schema;

namespace Zoo;

// Inheritance: Animal, Dog and Cat are all left unmapped.
public class Animal
{
    public int Id { get; set; }
    public string Name { get; set; } = null!;
}

public class Dog : Animal
{
    public int Bones { get; set; }
}

public class Cat : Animal
{
    public bool Indoor { get; set; }
}

// An audit base class that is not in the model: its properties are the
// entity's own (not inheritance).
public abstract class Audited
{
    public int Id { get; set; }
    public System.DateTime CreatedAt { get; set; }
}

public class Keeper : Audited
{
    public string Name { get; set; } = null!;
    public Address Home { get; set; } = null!;
    public List<string> Nicknames { get; set; } = new();
    public ICollection<Course> Courses { get; set; } = new List<Course>();
}

[Owned]
public class Address
{
    public string Street { get; set; } = null!;
}

public class Course
{
    public int Id { get; set; }
    public string Title { get; set; } = null!;
    public ICollection<Keeper> Keepers { get; set; } = new List<Keeper>();
    public Animal Mascot { get; set; } = null!;
    public int MascotId { get; set; }
}

// Table splitting: both map to "Pens".
public class Pen
{
    public int Id { get; set; }
}

public class PenDetail
{
    public int Id { get; set; }
    public string Notes { get; set; } = null!;
}

public class ZooContext : DbContext
{
    public DbSet<Animal> Animals { get; set; } = null!;
    public DbSet<Dog> Dogs { get; set; } = null!;
    public DbSet<Cat> Cats { get; set; } = null!;
    public DbSet<Keeper> Keepers { get; set; } = null!;
    public DbSet<Course> Courses { get; set; } = null!;
    public DbSet<Pen> Pens { get; set; } = null!;
    public DbSet<PenDetail> PenDetails { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.Entity<PenDetail>().ToTable("Pens");
    }
}
